package io.github.nativeview.share;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.IntentSender;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;

import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Pure-Java Direct-FFI bridge for {@code packages/modules/share/android/jni/Core.cpp} (linked into
 * {@code libnv_android_shell.so}), enabling zero-Kotlin {@code android-view} APKs to present the
 * native Android ShareSheet ({@link Intent#createChooser}) with real {@link Intent#EXTRA_CHOSEN_COMPONENT}
 * completion and {@code onActivityResult} dismissal reporting.
 */
public final class ShareNative implements NativeShareHost.ActivityResultDelegate {
    private static final int REQUEST_CODE_BASE = 0x5300;
    private static final int REQUEST_CODE_MAX = 0x7EFF;
    private static final int MAX_CANCEL_TOMBSTONES = 256;
    private static final int MAX_RECENT_CHOSEN = 64;
    private static final String ACTION_CHOSEN_PREFIX = "io.github.nativeview.share.JAVA_CHOSEN";
    private static final String EXTRA_NV_REQUEST_CODE = "io.github.nativeview.share.REQUEST_CODE";

    private static final Object STATIC_LOCK = new Object();
    private static ShareNative activeHost;
    private static int refCount;

    private final NativeShareHost nativeHost;
    private final Handler mainHandler;
    private final Looper mainLooper;
    private final Object lock = new Object();
    private final Map<Integer, Long> requestIdByCode = new HashMap<>();
    private final Map<Long, Integer> codeByRequestId = new HashMap<>();
    private final LinkedHashSet<Integer> recentlyChosenCodes = new LinkedHashSet<>();
    private final LinkedHashSet<Long> cancelled = new LinkedHashSet<>();
    private final AtomicInteger nextReqCode = new AtomicInteger(REQUEST_CODE_BASE);
    private final String chosenAction;
    private volatile WeakReference<Activity> activityRef;
    private volatile boolean disposed;
    private boolean receiverRegistered;

    private final BroadcastReceiver chosenTargetReceiver = new BroadcastReceiver() {
        @Override
        @SuppressWarnings("deprecation")
        public void onReceive(Context context, Intent intent) {
            if (intent == null || !chosenAction.equals(intent.getAction())) return;
            final int reqCode = intent.getIntExtra(EXTRA_NV_REQUEST_CODE, 0);
            if (reqCode == 0) return;
            final ComponentName chosen = Build.VERSION.SDK_INT >= 33
                    ? intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT, ComponentName.class)
                    : intent.getParcelableExtra(Intent.EXTRA_CHOSEN_COMPONENT);
            onChooserTargetSelected(reqCode, chosen);
        }
    };

    private ShareNative(NativeShareHost nativeHost, Activity activity) {
        this.nativeHost = nativeHost;
        this.mainLooper = Looper.getMainLooper();
        this.mainHandler = this.mainLooper != null ? new Handler(this.mainLooper) : null;
        this.activityRef = activity != null ? new WeakReference<>(activity) : null;
        this.chosenAction = ACTION_CHOSEN_PREFIX + "." + System.identityHashCode(this);
        registerChosenReceiver();
        NativeShareHost.registerActiveDelegate(this);
    }

    /**
     * Registers the pure-Java Share Direct-FFI host for {@code activity} and returns an
     * {@link AutoCloseable} handle that tears down the registration on Activity destroy.
     */
    public static AutoCloseable registerForActivity(Activity activity) {
        if (activity == null) return null;
        final ShareNative instance;
        synchronized (STATIC_LOCK) {
            if (refCount == 0) {
                final ShareNative created = new ShareNative(new NativeShareHost(activity), activity);
                activeHost = created;
                final int rc;
                try {
                    rc = nativeRegister();
                } catch (UnsatisfiedLinkError e) {
                    activeHost = null;
                    created.dispose();
                    return null;
                }
                if (rc < 0) {
                    activeHost = null;
                    created.dispose();
                    return null;
                }
                instance = created;
            } else {
                instance = activeHost;
                if (instance != null) {
                    instance.onHostActivityAttached(activity);
                }
            }
            refCount += 1;
        }
        return () -> release(instance);
    }

    private static void release(ShareNative instance) {
        ShareNative toDispose = null;
        synchronized (STATIC_LOCK) {
            if (refCount == 0) return;
            refCount -= 1;
            if (refCount == 0) {
                try {
                    nativeUnregister();
                } catch (UnsatisfiedLinkError ignored) {
                }
                toDispose = activeHost;
                activeHost = null;
            }
        }
        if (toDispose != null) {
            toDispose.dispose();
        } else if (instance != null) {
            final Activity cur = NativeShareHost.currentHostActivity();
            instance.onHostActivityAttached(cur);
        }
    }

    @Override
    public void onHostActivityAttached(Activity activity) {
        activityRef = activity != null ? new WeakReference<>(activity) : null;
    }

    @Override
    public boolean onHostActivityResult(int requestCode, int resultCode, Intent data) {
        final boolean alreadyChosen;
        synchronized (lock) {
            alreadyChosen = recentlyChosenCodes.remove(requestCode);
        }
        if (alreadyChosen) {
            return true;
        }
        final Long reqId;
        synchronized (lock) {
            reqId = requestIdByCode.remove(requestCode);
            if (reqId != null) {
                codeByRequestId.remove(reqId);
            }
        }
        if (reqId == null) {
            return false;
        }
        if (disposed) {
            return true;
        }
        final int outcome = resultCode == Activity.RESULT_OK
                ? NativeShareHost.OUTCOME_COMPLETED
                : NativeShareHost.OUTCOME_DISMISSED;
        final byte[] actBytes = outcome == NativeShareHost.OUTCOME_COMPLETED
                ? "android.intent.action.SEND".getBytes(StandardCharsets.UTF_8)
                : null;
        completeNative(reqId, NativeShareHost.STATUS_OK, outcome, actBytes);
        return true;
    }

    private void onChooserTargetSelected(int requestCode, ComponentName component) {
        final Long reqId;
        synchronized (lock) {
            if (disposed) return;
            reqId = requestIdByCode.remove(requestCode);
            if (reqId != null) {
                codeByRequestId.remove(reqId);
                if (recentlyChosenCodes.size() >= MAX_RECENT_CHOSEN) {
                    final Iterator<Integer> it = recentlyChosenCodes.iterator();
                    if (it.hasNext()) {
                        it.next();
                        it.remove();
                    }
                }
                recentlyChosenCodes.add(requestCode);
            }
        }
        if (reqId == null) return;
        String activityType = component != null ? component.flattenToShortString() : null;
        if (activityType == null || activityType.isEmpty() || !ShareValidator.isValidActivityType(activityType)) {
            activityType = "android.intent.action.SEND";
        }
        completeNative(
                reqId,
                NativeShareHost.STATUS_OK,
                NativeShareHost.OUTCOME_COMPLETED,
                activityType.getBytes(StandardCharsets.UTF_8));
    }

    private int startShare(
            long requestId,
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        if (disposed) {
            return NativeShareHost.STATUS_CANCELLED;
        }
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) {
            return NativeShareHost.STATUS_INVALID_ARG;
        }
        final int reqCode = allocateRequestCode();
        Long superseded = null;
        synchronized (lock) {
            if (disposed || cancelled.remove(requestId)) {
                return NativeShareHost.STATUS_CANCELLED;
            }
            final Integer prevCode = codeByRequestId.put(requestId, reqCode);
            if (prevCode != null) {
                superseded = requestIdByCode.remove(prevCode);
            }
            requestIdByCode.put(reqCode, requestId);
        }
        if (superseded != null) {
            completeNative(superseded, NativeShareHost.STATUS_CANCELLED, 0, null);
        }

        final Runnable launch = () -> {
            final boolean active;
            synchronized (lock) {
                final Integer cur = codeByRequestId.get(requestId);
                active = !disposed && cur != null && cur == reqCode;
            }
            if (!active) return;

            final Activity refAct = activityRef != null ? activityRef.get() : null;
            final Activity activity = refAct != null ? refAct : NativeShareHost.currentHostActivity();
            final boolean useResultCode = activity != null && !activity.isFinishing() && !activity.isDestroyed();
            final IntentSender chosenSender = createChosenIntentSender(reqCode);
            final int status = nativeHost.launchShare(
                    activity,
                    useResultCode ? reqCode : 0,
                    title,
                    text,
                    url,
                    filePaths,
                    subject,
                    chosenSender);

            if (status != NativeShareHost.STATUS_OK) {
                final boolean removed = removeIfMatching(requestId, reqCode);
                if (removed) {
                    completeNative(requestId, status, 0, null);
                }
                return;
            }
            if (!useResultCode) {
                final boolean removed = removeIfMatching(requestId, reqCode);
                if (removed) {
                    completeNative(
                            requestId,
                            NativeShareHost.STATUS_OK,
                            NativeShareHost.OUTCOME_COMPLETED,
                            "android.intent.action.SEND".getBytes(StandardCharsets.UTF_8));
                }
            }
        };

        if (mainHandler != null && Looper.myLooper() != mainLooper) {
            mainHandler.post(launch);
        } else {
            launch.run();
        }
        return NativeShareHost.STATUS_OK;
    }

    private void cancelRequest(long requestId) {
        synchronized (lock) {
            final Integer code = codeByRequestId.remove(requestId);
            if (code != null) {
                requestIdByCode.remove(code);
            } else {
                if (cancelled.size() >= MAX_CANCEL_TOMBSTONES) {
                    final Iterator<Long> it = cancelled.iterator();
                    if (it.hasNext()) {
                        it.next();
                        it.remove();
                    }
                }
                cancelled.add(requestId);
            }
        }
    }

    private boolean removeIfMatching(long requestId, int reqCode) {
        synchronized (lock) {
            final Integer cur = codeByRequestId.get(requestId);
            if (cur != null && cur == reqCode) {
                codeByRequestId.remove(requestId);
                requestIdByCode.remove(reqCode);
                return true;
            }
            return false;
        }
    }

    private void dispose() {
        disposed = true;
        final List<Long> pending;
        synchronized (lock) {
            pending = new ArrayList<>(requestIdByCode.values());
            requestIdByCode.clear();
            codeByRequestId.clear();
            recentlyChosenCodes.clear();
            cancelled.clear();
        }
        NativeShareHost.unregisterActiveDelegate(this);
        unregisterChosenReceiver();
        for (Long reqId : pending) {
            completeNative(reqId, NativeShareHost.STATUS_CANCELLED, 0, null);
        }
    }

    private IntentSender createChosenIntentSender(int requestCode) {
        try {
            final Context ctx = nativeHost.appContext();
            final Intent callback = new Intent(chosenAction)
                    .setPackage(ctx.getPackageName())
                    .putExtra(EXTRA_NV_REQUEST_CODE, requestCode);
            final int flags = PendingIntent.FLAG_UPDATE_CURRENT
                    | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
            final PendingIntent pi = PendingIntent.getBroadcast(ctx, requestCode, callback, flags);
            return pi != null ? pi.getIntentSender() : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    @SuppressWarnings("deprecation")
    private void registerChosenReceiver() {
        try {
            final Context ctx = nativeHost.appContext();
            final IntentFilter filter = new IntentFilter(chosenAction);
            if (Build.VERSION.SDK_INT >= 33) {
                ctx.registerReceiver(chosenTargetReceiver, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                ctx.registerReceiver(chosenTargetReceiver, filter);
            }
            receiverRegistered = true;
        } catch (Throwable ignored) {
            receiverRegistered = false;
        }
    }

    private void unregisterChosenReceiver() {
        if (!receiverRegistered) return;
        receiverRegistered = false;
        try {
            nativeHost.appContext().unregisterReceiver(chosenTargetReceiver);
        } catch (Throwable ignored) {
        }
    }

    private int allocateRequestCode() {
        while (true) {
            final int cur = nextReqCode.get();
            final int next = cur >= REQUEST_CODE_MAX ? REQUEST_CODE_BASE : cur + 1;
            if (nextReqCode.compareAndSet(cur, next)) return cur;
        }
    }

    private static void completeNative(long requestId, int status, int outcome, byte[] activityType) {
        try {
            nativeCompleteShare(requestId, status, outcome, activityType);
        } catch (UnsatisfiedLinkError ignored) {
        }
    }

    private static String fromUtf8(byte[] bytes) {
        return bytes == null ? null : new String(bytes, StandardCharsets.UTF_8);
    }

    static int canShareFromNative() {
        final ShareNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        return host != null && host.nativeHost.canShare() ? 1 : 0;
    }

    static int shareFromNative(
            long requestId,
            byte[] title,
            byte[] text,
            byte[] url,
            byte[][] filePaths,
            byte[] subject) {
        final ShareNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) return NativeShareHost.STATUS_UNSUPPORTED;
        final List<String> files = new ArrayList<>(filePaths != null ? filePaths.length : 0);
        if (filePaths != null) {
            for (byte[] fp : filePaths) {
                files.add(fp != null ? new String(fp, StandardCharsets.UTF_8) : "");
            }
        }
        return host.startShare(
                requestId,
                fromUtf8(title),
                fromUtf8(text),
                fromUtf8(url),
                files,
                fromUtf8(subject));
    }

    static void cancelFromNative(long requestId) {
        final ShareNative host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host != null) {
            host.cancelRequest(requestId);
        }
    }

    private static native int nativeRegister();

    private static native void nativeUnregister();

    private static native void nativeCompleteShare(long requestId, int status, int outcome, byte[] activityType);
}
