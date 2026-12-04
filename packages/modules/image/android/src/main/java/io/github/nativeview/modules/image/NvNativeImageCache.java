package io.github.nativeview.modules.image;

/**
 * Thin JNI bridge to {@code nv_image_cache_*} in {@code libnativeview_image} (via
 * {@code libnv_android_shell}). Returns {@code 0} / {@code false} when the native library is not
 * loaded (e.g. pure-JVM unit tests).
 */
final class NvNativeImageCache {
    private NvNativeImageCache() {}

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
