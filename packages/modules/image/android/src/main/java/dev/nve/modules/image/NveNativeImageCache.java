package dev.nve.modules.image;

/**
 * Thin JNI bridge to {@code nve_image_cache_*} in {@code libnve_runtime} (via
 * {@code libnve_android_shell}). Returns {@code 0} / {@code false} when the native library is not
 * loaded (e.g. pure-JVM unit tests).
 */
final class NveNativeImageCache {
    static final int STATUS_MISS = 0;
    static final int STATUS_HIT = 1;
    static final int STATUS_IN_FLIGHT = 2;
    static final int STATUS_FAILED_BACKOFF = 3;
    static final int STATUS_INVALID = 4;

    static final int PRESSURE_MODERATE = 1;
    static final int PRESSURE_BACKGROUND = 2;
    static final int PRESSURE_CRITICAL = 3;

    private NveNativeImageCache() {}

    static long tryCreate(int maxEntries, long maxBytes) {
        try {
            return nativeCreate(maxEntries, maxBytes);
        } catch (UnsatisfiedLinkError ignored) {
            return 0L;
        }
    }

    static native long nativeCreate(int maxEntries, long maxBytes);

    static native void nativeDestroy(long handle);

    static native Object nativeLookup(
            long handle, String key, float targetW, float targetH, long nowMs, int[] outMeta);

    static native boolean nativeDeliver(
            long handle,
            String key,
            int bucket,
            int generation,
            int width,
            int height,
            long byteCost,
            Object bitmap,
            long nowMs);

    static native void nativeFail(long handle, String key, int bucket, int generation, long nowMs);

    static native void nativeCancel(long handle, String key, int bucket, int generation);

    static native boolean nativeTrim(long handle, int level);

    static native long[] nativeStats(long handle);
}
