package io.github.nativeview.modules.gpu_canvas;

/**
 * JNI declarations for native {@code AHardwareBuffer} reference-count acquisition/release,
 * {@code HardwareBuffer} wrapping on Android API 26+, and wire-safe {@code nv pair} bridge
 * registration. Falls back gracefully when the native library is unavailable (e.g. JVM /
 * Robolectric unit tests).
 */
public final class GpuSurfaceNative {
    private GpuSurfaceNative() {}

    /**
     * Registers the wire-safe {@code GpuSurface} bridge rejecting remote {@code publish_gpu_frame}
     * calls with {@code NV_MOD_UNSUPPORTED} so untrusted remote pointers never reach native code.
     */
    public static boolean registerWireSafeBridge(long wireRegFnPtr) {
        if (wireRegFnPtr == 0L) return false;
        try {
            return nativeRegisterWireSafeBridge(wireRegFnPtr);
        } catch (UnsatisfiedLinkError e) {
            return false;
        }
    }

    public static boolean supportsHardwareBuffer() {
        try {
            return nativeSupportsHardwareBuffer();
        } catch (UnsatisfiedLinkError e) {
            return false;
        }
    }

    public static boolean retainHardwareBuffer(long rawHandle) {
        if (rawHandle == 0L) return false;
        try {
            return nativeRetainHardwareBuffer(rawHandle);
        } catch (UnsatisfiedLinkError e) {
            return false;
        }
    }

    public static void releaseHardwareBuffer(long rawHandle) {
        if (rawHandle == 0L) return;
        try {
            nativeReleaseHardwareBuffer(rawHandle);
        } catch (UnsatisfiedLinkError ignored) {
            // Native host library not loaded in JVM tests.
        }
    }

    public static Object wrapHardwareBuffer(long rawHandle) {
        if (rawHandle == 0L) return null;
        try {
            return nativeWrapHardwareBuffer(rawHandle);
        } catch (UnsatisfiedLinkError e) {
            return null;
        }
    }

    private static native boolean nativeRegisterWireSafeBridge(long wireRegFnPtr);
    private static native boolean nativeSupportsHardwareBuffer();
    private static native boolean nativeRetainHardwareBuffer(long rawHandle);
    private static native void nativeReleaseHardwareBuffer(long rawHandle);
    private static native Object nativeWrapHardwareBuffer(long rawHandle);
}
