package io.github.nativeview.linking;

import io.github.nativeview.host.WireCodec;

import java.nio.charset.StandardCharsets;

/**
 * Platform-free core of the Android Linking leaf: the JNI half of
 * {@code android/jni/Core.cpp} (the shared C++ {@code nv::linking_cxx::LinkingUrlRelay}
 * backed by Rust {@code nv_linking_queue_*} in {@code libnv_runtime}, linked into
 * {@code libnv_android_shell.so}), its registration refcount, and the
 * {@link Opener} the C++ {@code openUrl} / {@code canOpenUrl} ops call back into.
 * {@link NativeLinkingHost} binds it to Android {@code Intent}s; tests bind a plain JVM opener.
 *
 * <p>Incoming deep links are addressed to the receiving Activity's surface id ({@code getIntent()}
 * and {@code onNewIntent} are per Activity instance), or {@code 0} = broadcast: each is queued, then
 * a payload-free {@code url_received} wakes that surface, which drains {@code take_pending_url()}.
 */
public final class LinkingNative {
    /** Outgoing URL handler for already contract-validated URLs (called from any thread). */
    public interface Opener {
        /** Opens {@code url}; returns an {@code NvModStatus} code. */
        int open(String url);

        /** Returns {@code 1} / {@code 0} for can / cannot open, or a negative status. */
        int canOpen(String url);
    }

    @FunctionalInterface
    interface ConsumedListener {
        void onUrlConsumed(int surfaceId, String url);
    }

    private static volatile ConsumedListener consumedListener;
    private static final Object LOCK = new Object();
    private static volatile Opener opener;
    private static int refCount;

    private LinkingNative() {}

    /** Registers the Linking host ops (refcounted). Returns an {@code NvModStatus} code. */
    public static int acquire(Opener urlOpener) {
        synchronized (LOCK) {
            if (refCount == 0) {
                opener = urlOpener;
                final int rc = nativeRegister();
                if (rc < 0) {
                    opener = null;
                    return rc;
                }
            }
            refCount += 1;
            return WireCodec.ModStatus.OK.code;
        }
    }

    /**
     * Releases one reference; the last one unregisters the host ops. Across configuration-change
     * recreation ({@code changingConfigurations}) the pending queue survives so undrained deep
     * links reach the next runtime; otherwise (the task really ended) it is cleared.
     */
    public static void release(boolean changingConfigurations) {
        synchronized (LOCK) {
            if (refCount == 0) return;
            refCount -= 1;
            if (refCount > 0) return;
            nativeUnregister();
            if (!changingConfigurations) nativeClear();
            opener = null;
        }
    }

    /** Queues an incoming deep link for {@code surfaceId} ({@code 0} = broadcast), then wakes it. */
    public static int deliver(int surfaceId, String url) {
        return nativeDeliver(surfaceId, url.getBytes(StandardCharsets.UTF_8), false);
    }

    /**
     * Replays a launch deep link into {@code surfaceId}'s freshly started runtime: queued (and the
     * surface woken) unless the identical entry is still undrained, so a recreation never
     * duplicates it.
     */
    public static int deliverLaunch(int surfaceId, String url) {
        return nativeDeliver(surfaceId, url.getBytes(StandardCharsets.UTF_8), true);
    }

    /** Drops the undrained deep links targeted at a finished Activity's surface. */
    public static void discardSurface(int surfaceId) {
        nativeDiscardSurface(surfaceId);
    }

    static int openUrlFromNative(byte[] url) {
        final Opener o = opener;
        return o == null ? WireCodec.ModStatus.UNSUPPORTED.code : o.open(new String(url, StandardCharsets.UTF_8));
    }

    static int canOpenUrlFromNative(byte[] url) {
        final Opener o = opener;
        return o == null ? 0 : o.canOpen(new String(url, StandardCharsets.UTF_8));
    }

    static void setConsumedListener(ConsumedListener listener) {
        consumedListener = listener;
    }

    static void onUrlConsumedFromNative(int surfaceId, byte[] url) {
        final ConsumedListener listener = consumedListener;
        if (listener != null) {
            listener.onUrlConsumed(surfaceId, url == null ? null : new String(url, StandardCharsets.UTF_8));
        }
    }

    private static native int nativeRegister();

    private static native void nativeUnregister();

    private static native void nativeClear();

    private static native int nativeDeliver(int surfaceId, byte[] utf8, boolean launch);

    private static native void nativeDiscardSurface(int surfaceId);
}
