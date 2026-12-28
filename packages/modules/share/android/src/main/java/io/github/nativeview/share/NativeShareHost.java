package io.github.nativeview.share;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.IntentSender;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import java.io.File;
import java.lang.ref.WeakReference;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/**
 * Pure Android SDK share sheet host (zero AndroidX) built on {@link Intent#ACTION_SEND},
 * {@link Intent#ACTION_SEND_MULTIPLE}, and {@link Intent#createChooser(Intent, CharSequence, IntentSender)}.
 *
 * <p>File shares must resolve to {@code content://} URIs with a non-empty authority.
 * Hosts can provide an app-specific resolver for approved files. Without one, bare paths are
 * rejected. Raw {@code file://} URIs are always rejected. All shared {@code content://} URIs are
 * attached to {@link ClipData} with {@link Intent#FLAG_GRANT_READ_URI_PERMISSION} on both the inner
 * send intent and the returned chooser intent.
 */
public final class NativeShareHost {
    public static final int STATUS_OK = 0;
    public static final int STATUS_UNSUPPORTED = -2;
    public static final int STATUS_PERMISSION_DENIED = -3;
    public static final int STATUS_INVALID_ARG = -4;
    public static final int STATUS_CANCELLED = -6;
    public static final int STATUS_IO_ERROR = -7;
    public static final int STATUS_INTERNAL_ERROR = -8;

    public static final int OUTCOME_COMPLETED = 1;
    public static final int OUTCOME_DISMISSED = 2;

    /** Callback hook used by {@code AndroidShareHost} to receive host Activity results. */
    public interface ActivityResultDelegate {
        void onHostActivityAttached(Activity activity);

        boolean onHostActivityResult(int requestCode, int resultCode, Intent data);
    }

    private static final Object HOST_LOCK = new Object();
    private static final int REQUEST_CODE_BASE = 0x5300;
    private static final int REQUEST_CODE_MAX = 0x7EFF;
    private static int nextRequestCode = REQUEST_CODE_BASE;
    private static WeakReference<Activity> hostActivityRef;
    private static WeakReference<ActivityResultDelegate> activeDelegateRef;
    private static AutoCloseable activeRegistration;
    private static Object activeKotlinHost;

    /** Returns a grantable content URI, or rejects any file outside the host's export scope. */
    @FunctionalInterface
    public interface FileUriProvider {
        Uri forFile(File file);
    }

    private final Context appContext;
    private final FileUriProvider fileUris;

    public NativeShareHost(Context context) {
        this(context, null);
    }

    public NativeShareHost(Context context, FileUriProvider fileUris) {
        this.fileUris = fileUris;
        if (context == null) {
            throw new IllegalArgumentException("context must not be null");
        }
        Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
    }

    /**
     * Activity results can arrive after Android recreates the Activity and its last host.
     * Keep the chooser sequence alive across both Java and Kotlin host lifetimes so a late
     * result cannot immediately reuse the first code of the replacement host.
     */
    static int allocateRequestCode() {
        synchronized (HOST_LOCK) {
            final int code = nextRequestCode;
            nextRequestCode = code == REQUEST_CODE_MAX ? REQUEST_CODE_BASE : code + 1;
            return code;
        }
    }

    /** Registers the active Kotlin {@code AndroidShareHost} delegate to receive Activity results. */
    public static void registerActiveDelegate(ActivityResultDelegate delegate) {
        Activity current;
        synchronized (HOST_LOCK) {
            activeDelegateRef = delegate != null ? new WeakReference<>(delegate) : null;
            current = hostActivityRef != null ? hostActivityRef.get() : null;
        }
        if (delegate != null && current != null) {
            delegate.onHostActivityAttached(current);
        }
    }

    /** Unregisters {@code delegate} if it is currently the active delegate. */
    public static void unregisterActiveDelegate(ActivityResultDelegate delegate) {
        synchronized (HOST_LOCK) {
            if (activeDelegateRef != null && activeDelegateRef.get() == delegate) {
                activeDelegateRef = null;
            }
        }
    }

    /** Returns the currently attached host {@link Activity}, if alive. */
    public static Activity currentHostActivity() {
        synchronized (HOST_LOCK) {
            return hostActivityRef != null ? hostActivityRef.get() : null;
        }
    }

    /**
     * Called from {@code NvMainActivity.onCreate}: binds the host {@link Activity} and registers
     * the Direct-FFI share host automatically — preferring the Kotlin {@code AndroidShareHost} +
     * {@code ShareHostBridge} when present on the classpath and falling back to pure-Java
     * {@link ShareNative} in zero-Kotlin {@code android-view} builds.
     */
    public static void onHostCreate(Activity activity) {
        if (activity == null) return;
        ActivityResultDelegate delegate;
        synchronized (HOST_LOCK) {
            hostActivityRef = new WeakReference<>(activity);
            if (activeKotlinHost == null && activeRegistration == null) {
                tryRegisterDirectHostLocked(activity);
            }
            delegate = activeDelegateRef != null ? activeDelegateRef.get() : null;
        }
        if (delegate != null) {
            delegate.onHostActivityAttached(activity);
        }
    }

    /** Called from {@code NvMainActivity.onActivityResult} to complete pending share requests. */
    public static boolean onHostActivityResult(int requestCode, int resultCode, Intent data) {
        ActivityResultDelegate delegate;
        synchronized (HOST_LOCK) {
            delegate = activeDelegateRef != null ? activeDelegateRef.get() : null;
        }
        return delegate != null && delegate.onHostActivityResult(requestCode, resultCode, data);
    }

    /** Called from {@code NvMainActivity.onDestroy} to detach and dispose any auto-registered host. */
    public static void onHostDestroy(Activity activity) {
        ActivityResultDelegate delegate = null;
        AutoCloseable toClose = null;
        Object kotlinHostToDispose = null;
        synchronized (HOST_LOCK) {
            if (hostActivityRef != null && hostActivityRef.get() == activity) {
                hostActivityRef = null;
                delegate = activeDelegateRef != null ? activeDelegateRef.get() : null;
                toClose = activeRegistration;
                activeRegistration = null;
                kotlinHostToDispose = activeKotlinHost;
                activeKotlinHost = null;
            }
        }
        if (delegate != null) {
            delegate.onHostActivityAttached(null);
        }
        if (toClose != null) {
            try {
                toClose.close();
            } catch (Throwable ignored) {
            }
        }
        if (kotlinHostToDispose != null) {
            try {
                Method dispose = kotlinHostToDispose.getClass().getMethod("dispose");
                dispose.invoke(kotlinHostToDispose);
            } catch (Throwable ignored) {
            }
        }
    }

    private static void tryRegisterDirectHostLocked(Activity activity) {
        try {
            Class<?> hostCls = Class.forName("io.github.nativeview.share.AndroidShareHost");
            Class<?> bridgeCls = Class.forName("io.github.nativeview.hybrid.ShareHostBridge");
            Class<?> ifaceCls = Class.forName("io.github.nativeview.hybrid.ShareProvider");
            Class<?> runtimeCls = Class.forName("io.github.nativeview.host.NativeRuntime");

            long regFn = (Long) runtimeCls.getMethod("registerHostOpsPtr").invoke(null);
            long unregFn = (Long) runtimeCls.getMethod("unregisterHostOpsPtr").invoke(null);
            long wireFn = (Long) runtimeCls.getMethod("registerWireBridgePtr").invoke(null);
            if (regFn != 0L) {
                Object host = hostCls.getConstructor(Context.class, Activity.class, java.util.concurrent.Executor.class)
                        .newInstance(activity.getApplicationContext(), activity, null);
                Object bridgeInstance = bridgeCls.getField("INSTANCE").get(null);
                Method register = bridgeCls.getMethod(
                        "register", long.class, ifaceCls, long.class, long.class);
                Object reg = register.invoke(bridgeInstance, regFn, host, unregFn, wireFn);
                if (reg instanceof AutoCloseable) {
                    activeKotlinHost = host;
                    activeRegistration = (AutoCloseable) reg;
                    return;
                }
            }
        } catch (Throwable ignored) {
            // Kotlin bridge absent (pure-Java android-view build) or native runtime unavailable.
        }
        final AutoCloseable javaReg = ShareNative.registerForActivity(activity);
        if (javaReg != null) {
            activeRegistration = javaReg;
        }
    }

    /**
     * Checks via {@link PackageManager#resolveActivity(Intent, int)} whether at least one
     * share target can handle {@link Intent#ACTION_SEND} for plain text.
     */
    public boolean canShare() {
        PackageManager pm = appContext.getPackageManager();
        if (pm == null) return false;
        Intent probe = new Intent(Intent.ACTION_SEND);
        probe.setType("text/plain");
        return resolveActivityCompat(pm, probe);
    }

    /** Validate the entire request and attachment metadata before probing chooser availability. */
    String stageAttachment(String title, String text, String url, List<String> paths,
                           String subject, String name, String mime, java.nio.ByteBuffer bytes)
            throws java.io.IOException {
        if (bytes == null || !AttachmentProvider.isValid(name, mime)
                || !ShareValidator.isValidPayload(title, text, url, paths, subject, true)
                || (!paths.isEmpty() && buildChooserIntent(title, text, url, paths, subject) == null)) {
            throw new IllegalArgumentException("Invalid attachment payload");
        }
        PackageManager pm = appContext.getPackageManager();
        if (pm == null || !resolveActivityCompat(pm, new Intent(Intent.ACTION_CHOOSER))) {
            throw new ActivityNotFoundException("No share chooser");
        }
        return AttachmentProvider.stage(appContext, name, mime, bytes);
    }

    IntentSender createChosenIntentSender(String chosenAction, String extraKey, int requestCode) {
        try {
            Intent cb = new Intent(chosenAction).setPackage(appContext.getPackageName()).putExtra(extraKey, requestCode);
            int flags = android.app.PendingIntent.FLAG_UPDATE_CURRENT
                    | (Build.VERSION.SDK_INT >= 31 ? android.app.PendingIntent.FLAG_MUTABLE : 0);
            android.app.PendingIntent pi = android.app.PendingIntent.getBroadcast(appContext, requestCode, cb, flags);
            return pi != null ? pi.getIntentSender() : null;
        } catch (Throwable ignored) { return null; }
    }

    @SuppressWarnings("deprecation")
    boolean registerReceiverCompat(android.content.BroadcastReceiver receiver, String action) {
        try {
            android.content.IntentFilter filter = new android.content.IntentFilter(action);
            if (Build.VERSION.SDK_INT >= 33) appContext.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED);
            else appContext.registerReceiver(receiver, filter);
            return true;
        } catch (Throwable ignored) { return false; }
    }

    void unregisterReceiverQuietly(android.content.BroadcastReceiver receiver) {
        try { appContext.unregisterReceiver(receiver); } catch (Throwable ignored) {}
    }

    @SuppressWarnings("deprecation")
    static android.content.ComponentName extractChosenComponent(Intent intent) {
        return Build.VERSION.SDK_INT >= 33
                ? intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT, android.content.ComponentName.class)
                : intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT);
    }

    void discardAttachment(String staged) {
        AttachmentProvider.discard(appContext, staged);
    }

    /**
     * Builds the validated Android chooser {@link Intent} for the supplied payload, or returns
     * {@code null} when the payload is invalid or contains disallowed raw {@code file://} paths.
     */
    public Intent buildChooserIntent(
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        return buildChooserIntent(title, text, url, filePaths, subject, null);
    }

    /**
     * Builds the validated Android chooser {@link Intent}, optionally supplying an
     * {@link IntentSender} (API 22+) that receives {@link Intent#EXTRA_CHOSEN_COMPONENT} when the
     * user picks a target application.
     */
    public Intent buildChooserIntent(
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject,
            IntentSender chosenComponentSender) {
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) {
            return null;
        }

        ArrayList<Uri> streamUris = new ArrayList<>();
        if (filePaths != null && !filePaths.isEmpty()) {
            for (String raw : filePaths) {
                Uri parsed;
                if (raw.startsWith("/") && fileUris != null) {
                    try {
                        parsed = fileUris.forFile(new File(raw));
                    } catch (IllegalArgumentException | SecurityException ex) {
                        return null;
                    }
                } else {
                    parsed = Uri.parse(raw);
                }
                String authority = parsed != null ? parsed.getAuthority() : null;
                if (parsed == null
                        || !"content".equalsIgnoreCase(parsed.getScheme())
                        || authority == null
                        || authority.isEmpty()) {
                    return null;
                }
                streamUris.add(parsed);
            }
        }

        final Intent sendIntent;
        if (streamUris.size() > 1) {
            sendIntent = new Intent(Intent.ACTION_SEND_MULTIPLE);
            sendIntent.setType("*/*");
            sendIntent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, streamUris);
            sendIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } else if (streamUris.size() == 1) {
            sendIntent = new Intent(Intent.ACTION_SEND);
            Uri stream = streamUris.get(0);
            String mime = (appContext.getPackageName() + ".nv.share").equals(stream.getAuthority())
                    ? appContext.getContentResolver().getType(stream) : null;
            sendIntent.setType(mime != null ? mime : "*/*");
            sendIntent.putExtra(Intent.EXTRA_STREAM, stream);
            sendIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } else {
            sendIntent = new Intent(Intent.ACTION_SEND);
            sendIntent.setType("text/plain");
        }

        CharSequence chooserTitle = (title != null && !title.isEmpty()) ? title : null;
        if (!streamUris.isEmpty()) {
            ClipData clipData = ClipData.newRawUri(chooserTitle, streamUris.get(0));
            for (int i = 1; i < streamUris.size(); ++i) {
                clipData.addItem(new ClipData.Item(streamUris.get(i)));
            }
            sendIntent.setClipData(clipData);
        }

        String combinedText = combineTextAndUrl(text, url);
        if (combinedText != null) {
            sendIntent.putExtra(Intent.EXTRA_TEXT, combinedText);
        }
        String effectiveSubject = (subject != null && !subject.isEmpty()) ? subject : title;
        if (effectiveSubject != null && !effectiveSubject.isEmpty()) {
            sendIntent.putExtra(Intent.EXTRA_SUBJECT, effectiveSubject);
        }
        if (title != null && !title.isEmpty()) {
            sendIntent.putExtra(Intent.EXTRA_TITLE, title);
        }

        Intent chooser = chosenComponentSender != null
                ? Intent.createChooser(sendIntent, chooserTitle, chosenComponentSender)
                : Intent.createChooser(sendIntent, chooserTitle);
        if (!streamUris.isEmpty()) {
            chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        }
        return chooser;
    }

    /** Convenience overload without a chooser target {@link IntentSender}. */
    public int launchShare(
            Activity activity,
            int requestCode,
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        return launchShare(activity, requestCode, title, text, url, filePaths, subject, null);
    }

    /**
     * Launches the native Android share chooser using {@code activity} when attached (via
     * {@link Activity#startActivityForResult(Intent, int)} if {@code requestCode > 0}), or
     * falls back to {@code appContext} with {@link Intent#FLAG_ACTIVITY_NEW_TASK}.
     */
    public int launchShare(
            Activity activity,
            int requestCode,
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject,
            IntentSender chosenComponentSender) {
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) {
            return STATUS_INVALID_ARG;
        }
        Intent chooser = buildChooserIntent(
                title, text, url, filePaths, subject, chosenComponentSender);
        if (chooser == null) {
            return STATUS_INVALID_ARG;
        }
        PackageManager pm = appContext.getPackageManager();
        if (pm == null || !resolveActivityCompat(pm, chooser)) {
            return STATUS_UNSUPPORTED;
        }
        try {
            if (activity != null && !activity.isFinishing() && !activity.isDestroyed()) {
                if (requestCode > 0) {
                    activity.startActivityForResult(chooser, requestCode);
                } else {
                    activity.startActivity(chooser);
                }
            } else {
                chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                appContext.startActivity(chooser);
            }
            return STATUS_OK;
        } catch (ActivityNotFoundException e) {
            return STATUS_UNSUPPORTED;
        } catch (SecurityException e) {
            return STATUS_PERMISSION_DENIED;
        } catch (Throwable t) {
            return STATUS_IO_ERROR;
        }
    }

    public static String combineTextAndUrl(String text, String url) {
        boolean hasText = text != null && ShareValidator.hasVisibleContent(text);
        boolean hasUrl = url != null && !url.isEmpty();
        if (hasText && hasUrl) {
            return text + "\n" + url;
        }
        if (hasText) return text;
        if (hasUrl) return url;
        return null;
    }

    @SuppressWarnings("deprecation")
    private static boolean resolveActivityCompat(PackageManager pm, Intent intent) {
        if (Build.VERSION.SDK_INT >= 33) {
            return pm.resolveActivity(intent, PackageManager.ResolveInfoFlags.of(0L)) != null;
        }
        return pm.resolveActivity(intent, 0) != null;
    }

    Context appContext() {
        return appContext;
    }
}
