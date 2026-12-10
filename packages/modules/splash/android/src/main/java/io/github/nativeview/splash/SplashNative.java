package io.github.nativeview.splash;

import io.github.nativeview.host.WireCodec;

import java.util.ArrayList;

/**
 * Pure-Java Direct-FFI bridge for {@code nativeview-splash} (zero Kotlin, zero AndroidX),
 * paired with {@code packages/modules/splash/android/jni/Core.cpp} in {@code libnv_android_shell.so}.
 */
public final class SplashNative {
    private static final Object STATIC_LOCK = new Object();
    private static final ArrayList<NativeSplashHost> HOST_STACK = new ArrayList<>();
    private static NativeSplashHost activeHost;
    private static boolean nativeRegistered;

    private SplashNative() {}

    /**
     * Registers {@code host} on the active splash stack, returning an {@link AutoCloseable}
     * teardown handle (or {@code null} when JNI is unavailable). Supports overlapping Activity
     * lifecycles (A create → B create → A destroy → B destroy) without leaking destroyed hosts.
     */
    public static AutoCloseable registerForActivity(NativeSplashHost host) {
        return registerForActivity(host, true);
    }

    /** Package-private overload allowing unit tests to verify stack lifecycle without JNI. */
    static AutoCloseable registerForActivity(NativeSplashHost host, boolean bindNative) {
        if (host == null) return null;
        synchronized (STATIC_LOCK) {
            if (bindNative && !nativeRegistered) {
                final int rc;
                try {
                    rc = nativeRegister();
                } catch (UnsatisfiedLinkError e) {
                    return null;
                }
                if (rc < 0) return null;
                nativeRegistered = true;
            }
            HOST_STACK.remove(host);
            HOST_STACK.add(host);
            activeHost = host;
        }

        final boolean[] closed = new boolean[] { false };
        return () -> {
            synchronized (STATIC_LOCK) {
                if (closed[0]) return;
                closed[0] = true;
                HOST_STACK.remove(host);
                activeHost = HOST_STACK.isEmpty() ? null : HOST_STACK.get(HOST_STACK.size() - 1);
                if (HOST_STACK.isEmpty() && nativeRegistered) {
                    nativeRegistered = false;
                    try {
                        nativeUnregister();
                    } catch (UnsatisfiedLinkError ignored) {
                        // Native library already unloaded or absent.
                    }
                }
            }
        };
    }

    /** Package-private accessor for tests verifying overlapping Activity stack behavior. */
    static NativeSplashHost activeHostForTest() {
        synchronized (STATIC_LOCK) {
            return activeHost;
        }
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
