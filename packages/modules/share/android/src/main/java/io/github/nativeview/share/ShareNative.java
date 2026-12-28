package io.github.nativeview.share;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentSender;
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

/** Pure-Java Direct-FFI bridge for {@code packages/modules/share/android/jni/Core.cpp} (zero-Kotlin {@code android-view} APKs). */
public final class ShareNative implements NativeShareHost.ActivityResultDelegate {
    private static final int MAX_CANCEL_TOMBSTONES = 256;
    private static final int MAX_RECENT_CHOSEN = 64;
    private static final String ACTION_CHOSEN_PREFIX = "io.github.nativeview.share.JAVA_CHOSEN";
    private static final String EXTRA_NV_REQUEST_CODE = "io.github.nativeview.share.REQUEST_CODE";
    private static final byte[] SEND_ACTION_BYTES = "android.intent.action.SEND".getBytes(StandardCharsets.UTF_8);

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
    private final String chosenAction;
    private volatile WeakReference<Activity> activityRef;
    private volatile boolean disposed;
    private boolean receiverRegistered;

    private final BroadcastReceiver chosenTargetReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (intent == null || !chosenAction.equals(intent.getAction())) return;
            final int reqCode = intent.getIntExtra(EXTRA_NV_REQUEST_CODE, 0);
            if (reqCode != 0) onChooserTargetSelected(reqCode, NativeShareHost.extractChosenComponent(intent));
        }
    };

    private ShareNative(NativeShareHost nativeHost, Activity activity) {
        this.nativeHost = nativeHost;
        this.mainLooper = Looper.getMainLooper();
        this.mainHandler = this.mainLooper != null ? new Handler(this.mainLooper) : null;
        this.activityRef = activity != null ? new WeakReference<>(activity) : null;
        this.chosenAction = ACTION_CHOSEN_PREFIX + "." + System.identityHashCode(this);
        this.receiverRegistered = nativeHost.registerReceiverCompat(chosenTargetReceiver, chosenAction);
        NativeShareHost.registerActiveDelegate(this);
    }

    public static AutoCloseable registerForActivity(Activity activity) {
        if (activity == null) return null;
        final ShareNative instance;
        synchronized (STATIC_LOCK) {
            if (refCount == 0) {
                final ShareNative created = new ShareNative(new NativeShareHost(activity), activity);
                activeHost = created;
                int rc;
                try { rc = nativeRegister(); } catch (UnsatisfiedLinkError e) { rc = -1; }
                if (rc < 0) { activeHost = null; created.dispose(); return null; }
                instance = created;
            } else {
                instance = activeHost;
                if (instance != null) instance.onHostActivityAttached(activity);
            }
            refCount += 1;
        }
        return () -> release(instance);
    }

    private static void release(ShareNative instance) {
        ShareNative toDispose = null;
        synchronized (STATIC_LOCK) {
            if (refCount == 0) return;
            if (--refCount == 0) {
                try { nativeUnregister(); } catch (UnsatisfiedLinkError ignored) {}
                toDispose = activeHost;
                activeHost = null;
            }
        }
        if (toDispose != null) toDispose.dispose();
        else if (instance != null) instance.onHostActivityAttached(NativeShareHost.currentHostActivity());
    }

    @Override
    public void onHostActivityAttached(Activity activity) { activityRef = activity != null ? new WeakReference<>(activity) : null; }

    @Override
    public boolean onHostActivityResult(int requestCode, int resultCode, Intent data) {
        final Long reqId;
        synchronized (lock) {
            if (recentlyChosenCodes.remove(requestCode)) return true;
            reqId = requestIdByCode.remove(requestCode);
            if (reqId != null) codeByRequestId.remove(reqId);
        }
        if (reqId == null) return false;
        if (disposed) return true;
        final boolean ok = resultCode == Activity.RESULT_OK;
        completeNative(reqId, NativeShareHost.STATUS_OK, ok ? NativeShareHost.OUTCOME_COMPLETED : NativeShareHost.OUTCOME_DISMISSED,
                ok ? SEND_ACTION_BYTES : null);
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
                    Iterator<Integer> it = recentlyChosenCodes.iterator();
                    if (it.hasNext()) { it.next(); it.remove(); }
                }
                recentlyChosenCodes.add(requestCode);
            }
        }
        if (reqId == null) return;
        String act = component != null ? component.flattenToShortString() : null;
        byte[] actBytes = (act != null && !act.isEmpty() && ShareValidator.isValidActivityType(act))
                ? act.getBytes(StandardCharsets.UTF_8) : SEND_ACTION_BYTES;
        completeNative(reqId, NativeShareHost.STATUS_OK, NativeShareHost.OUTCOME_COMPLETED, actBytes);
    }

    private int startShare(long requestId, String title, String text, String url, List<String> filePaths, String subject, String staged) {
        if (disposed) return NativeShareHost.STATUS_CANCELLED;
        if (!ShareValidator.isValidPayload(title, text, url, filePaths, subject)) return NativeShareHost.STATUS_INVALID_ARG;
        final int reqCode = NativeShareHost.allocateRequestCode();
        Long superseded = null;
        synchronized (lock) {
            if (disposed || cancelled.remove(requestId)) return NativeShareHost.STATUS_CANCELLED;
            Integer prev = codeByRequestId.put(requestId, reqCode);
            if (prev != null) superseded = requestIdByCode.remove(prev);
            requestIdByCode.put(reqCode, requestId);
        }
        if (superseded != null) completeNative(superseded, NativeShareHost.STATUS_CANCELLED, 0, null);

        final Runnable launch = () -> {
            final boolean active;
            synchronized (lock) { active = !disposed && Integer.valueOf(reqCode).equals(codeByRequestId.get(requestId)); }
            if (!active) { nativeHost.discardAttachment(staged); return; }
            Activity refAct = activityRef != null ? activityRef.get() : null;
            Activity activity = refAct != null ? refAct : NativeShareHost.currentHostActivity();
            boolean useResult = activity != null && !activity.isFinishing() && !activity.isDestroyed();
            IntentSender sender = nativeHost.createChosenIntentSender(chosenAction, EXTRA_NV_REQUEST_CODE, reqCode);
            int status = nativeHost.launchShare(activity, useResult ? reqCode : 0, title, text, url, filePaths, subject, sender);
            if (status != NativeShareHost.STATUS_OK) {
                nativeHost.discardAttachment(staged);
                if (removeIfMatching(requestId, reqCode)) completeNative(requestId, status, 0, null);
            } else if (!useResult && removeIfMatching(requestId, reqCode)) {
                completeNative(requestId, NativeShareHost.STATUS_OK, NativeShareHost.OUTCOME_COMPLETED, SEND_ACTION_BYTES);
            }
        };
        if (mainHandler != null && Looper.myLooper() != mainLooper) {
            if (!mainHandler.post(launch)) { removeIfMatching(requestId, reqCode); return NativeShareHost.STATUS_CANCELLED; }
        } else launch.run();
        return NativeShareHost.STATUS_OK;
    }

    private void cancelRequest(long requestId) {
        synchronized (lock) {
            Integer code = codeByRequestId.remove(requestId);
            if (code != null) requestIdByCode.remove(code);
            else {
                if (cancelled.size() >= MAX_CANCEL_TOMBSTONES) {
                    Iterator<Long> it = cancelled.iterator();
                    if (it.hasNext()) { it.next(); it.remove(); }
                }
                cancelled.add(requestId);
            }
        }
    }

    private boolean removeIfMatching(long requestId, int reqCode) {
        synchronized (lock) {
            if (!Integer.valueOf(reqCode).equals(codeByRequestId.get(requestId))) return false;
            codeByRequestId.remove(requestId);
            requestIdByCode.remove(reqCode);
            return true;
        }
    }

    private void dispose() {
        disposed = true;
        final List<Long> pending;
        synchronized (lock) {
            pending = new ArrayList<>(requestIdByCode.values());
            requestIdByCode.clear(); codeByRequestId.clear(); recentlyChosenCodes.clear(); cancelled.clear();
        }
        NativeShareHost.unregisterActiveDelegate(this);
        if (receiverRegistered) { receiverRegistered = false; nativeHost.unregisterReceiverQuietly(chosenTargetReceiver); }
        for (Long reqId : pending) completeNative(reqId, NativeShareHost.STATUS_CANCELLED, 0, null);
    }

    private static void completeNative(long requestId, int status, int outcome, byte[] activityType) {
        try { nativeCompleteShare(requestId, status, outcome, activityType); } catch (UnsatisfiedLinkError ignored) {}
    }

    private static String fromUtf8(byte[] bytes) { return bytes == null ? null : new String(bytes, StandardCharsets.UTF_8); }

    static int canShareFromNative() {
        final ShareNative host;
        synchronized (STATIC_LOCK) { host = activeHost; }
        return host != null && host.nativeHost.canShare() ? 1 : 0;
    }

    static int shareFromNative(long requestId, byte[] title, byte[] text, byte[] url, byte[][] filePaths,
                               byte[] subject, byte[] fileName, byte[] mimeType, java.nio.ByteBuffer bytes) {
        final ShareNative host;
        synchronized (STATIC_LOCK) { host = activeHost; }
        if (host == null) return NativeShareHost.STATUS_UNSUPPORTED;
        List<String> files = new ArrayList<>(filePaths != null ? filePaths.length : 0);
        if (filePaths != null) for (byte[] fp : filePaths) files.add(fp != null ? new String(fp, StandardCharsets.UTF_8) : "");
        String heading = fromUtf8(title), body = fromUtf8(text), link = fromUtf8(url), topic = fromUtf8(subject);
        String staged = null;
        if (fileName != null || mimeType != null || bytes != null) {
            if (host.disposed) return NativeShareHost.STATUS_CANCELLED;
            try {
                staged = host.nativeHost.stageAttachment(heading, body, link, files, topic, fromUtf8(fileName), fromUtf8(mimeType), bytes);
                files.add(staged);
            } catch (android.content.ActivityNotFoundException ex) { return NativeShareHost.STATUS_UNSUPPORTED; }
            catch (IllegalArgumentException ex) { return NativeShareHost.STATUS_INVALID_ARG; }
            catch (java.io.IOException ex) { return NativeShareHost.STATUS_IO_ERROR; }
        }
        int status = host.startShare(requestId, heading, body, link, files, topic, staged);
        if (status != NativeShareHost.STATUS_OK) host.nativeHost.discardAttachment(staged);
        return status;
    }

    static void cancelFromNative(long requestId) {
        final ShareNative host;
        synchronized (STATIC_LOCK) { host = activeHost; }
        if (host != null) host.cancelRequest(requestId);
    }

    private static native int nativeRegister();
    private static native void nativeUnregister();
    private static native void nativeCompleteShare(long requestId, int status, int outcome, byte[] activityType);
}
