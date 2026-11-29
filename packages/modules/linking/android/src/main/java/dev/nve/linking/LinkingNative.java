package dev.nve.linking;

import dev.nve.host.WireCodec;

import java.nio.charset.StandardCharsets;

/**
 * Platform-free core of the Android Linking leaf: the JNI half of
 * {@code cxx/android/NveLinkingAndroid.cpp} (the shared C++ {@code nve::linking_cxx::IncomingUrls}
 * contract queue, linked into {@code libnve_android_shell.so}), its registration refcount, and the
 * {@link Opener} the C++ {@code openUrl} / {@code canOpenUrl} ops call back into.
 * {@link NativeLinkingHost} binds it to Android {@code Intent}s; tests bind a plain JVM opener.
 *
 * <p>Incoming deep links are broadcast (Android delivers them per task, not per surface): each is
 * queued, then a payload-free {@code url_received} wakes the runtime, which drains
 * {@code take_pending_url()}.
 */
public final class LinkingNative {
    /** Outgoing URL handler for already contract-validated URLs (called from any thread). */
    public interface Opener {
        /** Opens {@code url}; returns an {@code NveModStatus} code. */
        int open(String url);

        /** Returns {@code 1} / {@code 0} for can / cannot open, or a negative status. */
        int canOpen(String url);
    }

    private static final Object LOCK = new Object();
    private static volatile Opener opener;
    private static int refCount;

    private LinkingNative() {}

    /** Registers the Linking host ops (refcounted). Returns an {@code NveModStatus} code. */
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

    /** Queues an incoming deep link (broadcast), then wakes the runtime. */
    public static int deliver(String url) {
        return nativeDeliver(url.getBytes(StandardCharsets.UTF_8), false);
    }

    /**
     * Replays a launch deep link into a freshly started runtime: queued (and the runtime woken)
     * unless the identical entry is still undrained, so a recreation never duplicates it.
     */
    public static int deliverLaunch(String url) {
        return nativeDeliver(url.getBytes(StandardCharsets.UTF_8), true);
    }

    static int openUrlFromNative(byte[] url) {
        final Opener o = opener;
        return o == null ? WireCodec.ModStatus.UNSUPPORTED.code : o.open(new String(url, StandardCharsets.UTF_8));
    }

    static int canOpenUrlFromNative(byte[] url) {
        final Opener o = opener;
        return o == null ? 0 : o.canOpen(new String(url, StandardCharsets.UTF_8));
    }

    private static native int nativeRegister();

    private static native void nativeUnregister();

    private static native void nativeClear();

    private static native int nativeDeliver(byte[] utf8, boolean launch);
}
