package io.github.nativeview.splash;

import io.github.nativeview.host.WireCodec;

/**
 * Pure-Java Direct-FFI bridge for {@code nativeview-splash} (zero Kotlin, zero AndroidX),
 * paired with {@code packages/modules/splash/android/jni/Core.cpp} in {@code libnv_android_shell.so}.
 */
public final class SplashNative {
    private static final Object STATIC_LOCK = new Object();
    private static NativeSplashHost activeHost;
    private static int refCount;

    private SplashNative() {}

    /**
     * Registers {@code host} as the active pure-Java splash Direct-FFI handler, returning an
     * {@link AutoCloseable} teardown handle (or {@code null} when JNI is unavailable).
     */
    public static AutoCloseable registerForActivity(NativeSplashHost host) {
        if (host == null) return null;
        final NativeSplashHost prev;
        synchronized (STATIC_LOCK) {
            prev = activeHost;
            activeHost = host;
            if (refCount == 0) {
                final int rc;
                try {
                    rc = nativeRegister();
                } catch (UnsatisfiedLinkError e) {
                    activeHost = prev;
                    return null;
                }
                if (rc < 0) {
                    activeHost = prev;
                    return null;
                }
            }
            refCount += 1;
        }

        final boolean[] closed = new boolean[] { false };
        return () -> {
            synchronized (STATIC_LOCK) {
                if (closed[0]) return;
                closed[0] = true;
                if (activeHost == host) {
                    activeHost = prev;
                }
                refCount = Math.max(0, refCount - 1);
                if (refCount == 0) {
                    try {
                        nativeUnregister();
                    } catch (UnsatisfiedLinkError ignored) {
                        // Native library already unloaded or absent.
                    }
                }
            }
        };
    }

    /** Called by JNI ({@code Core.cpp}). */
    static int preventAutoHideFromNative() {
        final NativeSplashHost host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        host.preventAutoHide();
        return WireCodec.ModStatus.OK.code;
    }

    /** Called by JNI ({@code Core.cpp}). */
    static int hideFromNative(int kindRaw, int durationMs, int scaleX1000) {
        final NativeSplashHost host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        return host.hide(kindRaw, durationMs, scaleX1000)
                ? WireCodec.ModStatus.OK.code
                : WireCodec.ModStatus.INVALID_ARG.code;
    }

    /** Called by JNI ({@code Core.cpp}). Returns {@code 1..3} or negative {@code NvModStatus}. */
    static int stateFromNative() {
        final NativeSplashHost host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) return NativeSplashHost.STATE_HIDDEN;
        return host.state();
    }

    /**
     * Called by JNI ({@code Core.cpp}). Populates 6 floats {@code [iconX, iconY, iconW, iconH,
     * vpW, vpH]} into {@code outValues} and returns bitflags ({@code bit0 = visible},
     * {@code bit1 = hasIconRect}) or negative {@code NvModStatus}.
     */
    static int metricsFromNative(float[] outValues) {
        if (outValues == null || outValues.length < 6) {
            return WireCodec.ModStatus.INVALID_ARG.code;
        }
        final NativeSplashHost host;
        synchronized (STATIC_LOCK) {
            host = activeHost;
        }
        if (host == null) {
            for (int i = 0; i < 6; i++) outValues[i] = 0f;
            return 0;
        }
        final NativeSplashHost.Metrics m = host.metrics();
        if (!SplashValidator.isValidMetrics(
                m.iconX, m.iconY, m.iconWidth, m.iconHeight, m.viewportWidth, m.viewportHeight)) {
            return WireCodec.ModStatus.INVALID_ARG.code;
        }
        outValues[0] = m.iconX;
        outValues[1] = m.iconY;
        outValues[2] = m.iconWidth;
        outValues[3] = m.iconHeight;
        outValues[4] = m.viewportWidth;
        outValues[5] = m.viewportHeight;
        return (m.visible ? 1 : 0) | (m.hasIconRect ? 2 : 0);
    }

    private static native int nativeRegister();
    private static native void nativeUnregister();
}
