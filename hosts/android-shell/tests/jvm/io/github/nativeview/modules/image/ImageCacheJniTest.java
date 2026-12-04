package io.github.nativeview.modules.image;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.modules.image.generated.NvImageCacheAbi;
import io.github.nativeview.modules.image.generated.NvImageCachePolicy;

/**
 * Desktop JVM JNI test (`-Xcheck:jni`) exercising all 8 {@link NvNativeImageCache} native methods
 * against live {@code libnv_android_shell} / {@code nv_image_cache_*}: create, lookup, deliver,
 * cancel, fail + backoff expiration, trim under all memory pressure levels, stats, and destroy.
 */
public final class ImageCacheJniTest {
    private static int passed;
    private static int failed;

    private ImageCacheJniTest() {}

    private static void that(boolean cond, String what) {
        if (cond) {
            passed++;
        } else {
            failed++;
            System.err.println("FAIL: " + what);
        }
    }

    private static void eq(long actual, long expected, String what) {
        that(actual == expected, what + ": expected " + expected + ", got " + actual);
    }

    public static void main(String[] args) {
        System.loadLibrary("nv_android_shell");

        final long h = NvNativeImageCache.tryCreate(16, 4096L);
        that(h != 0L, "tryCreate returns non-zero native cache handle");

        final long[] st0 = NvNativeImageCache.nativeStats(h);
        that(st0 != null && st0.length == 2 && st0[0] == 0L && st0[1] == 0L, "initial stats are zero");

        // 1. MISS -> IN_FLIGHT -> cancel -> MISS again.
        final int[] meta = new int[3];
        final Object miss1 = NvNativeImageCache.nativeLookup(h, "img://alpha", 0f, 0f, 100L, meta);
        that(miss1 == null, "first lookup returns null");
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_MISS, "first lookup is MISS");
        final int bucket1 = meta[1];
        final int gen1 = meta[2];

        final Object inflight = NvNativeImageCache.nativeLookup(h, "img://alpha", 0f, 0f, 101L, meta);
        that(inflight == null, "second lookup while in-flight returns null");
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_IN_FLIGHT, "second lookup is IN_FLIGHT");

        NvNativeImageCache.nativeCancel(h, "img://alpha", bucket1, gen1);
        final Object afterCancel = NvNativeImageCache.nativeLookup(h, "img://alpha", 0f, 0f, 102L, meta);
        that(afterCancel == null, "lookup after cancel returns null");
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_MISS, "lookup after cancel is MISS again");

        // 2. Deliver pins GlobalRef and HIT returns the exact Java object reference.
        final Object payloadA = new Object();
        that(NvNativeImageCache.nativeDeliver(h, "img://alpha", meta[1], meta[2], 64, 64, 1024L, payloadA, 103L),
                "nativeDeliver succeeds for payloadA");
        final Object hitA = NvNativeImageCache.nativeLookup(h, "img://alpha", 0f, 0f, 104L, meta);
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_HIT, "delivered key is HIT");
        that(hitA == payloadA, "HIT returns exact delivered Java object reference");

        final long[] st1 = NvNativeImageCache.nativeStats(h);
        that(st1 != null && st1[0] == 1L && st1[1] == 1024L, "stats reflect 1 entry / 1024 bytes");

        // 3. Failed decode backoff and expiration past FAILED_DECODE_RETRY_MS.
        NvNativeImageCache.nativeLookup(h, "img://broken", 0f, 0f, 200L, meta);
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_MISS, "broken key initially MISS");
        NvNativeImageCache.nativeFail(h, "img://broken", meta[1], meta[2], 200L);

        final Object backedOff = NvNativeImageCache.nativeLookup(
                h, "img://broken", 0f, 0f, 200L + NvImageCachePolicy.FAILED_DECODE_RETRY_MS - 1L, meta);
        that(backedOff == null, "backed-off lookup returns null");
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_FAILED_BACKOFF, "within retry window is FAILED_BACKOFF");

        final Object retried = NvNativeImageCache.nativeLookup(
                h, "img://broken", 0f, 0f, 200L + NvImageCachePolicy.FAILED_DECODE_RETRY_MS + 1L, meta);
        that(retried == null, "expired backoff lookup returns null");
        eq(meta[0], NvImageCacheAbi.IMAGE_LOOKUP_MISS, "past FAILED_DECODE_RETRY_MS returns MISS");
        NvNativeImageCache.nativeCancel(h, "img://broken", meta[1], meta[2]);

        // 4. Populate 4 entries (4096 bytes) and verify MODERATE, BACKGROUND, CRITICAL trim.
        for (int i = 1; i <= 3; i++) {
            final String k = "img://item" + i;
            NvNativeImageCache.nativeLookup(h, k, 0f, 0f, 300L + i, meta);
            that(NvNativeImageCache.nativeDeliver(h, k, meta[1], meta[2], 64, 64, 1024L, new Object(), 300L + i),
                    "deliver " + k);
        }
        final long[] stFull = NvNativeImageCache.nativeStats(h);
        that(stFull != null && stFull[0] == 4L && stFull[1] == 4096L, "stats reflect 4 entries / 4096 bytes");

        that(NvNativeImageCache.nativeTrim(h, NvAbi.MEMORY_PRESSURE_MODERATE), "trim MODERATE succeeds");
        final long[] stMod = NvNativeImageCache.nativeStats(h);
        that(stMod != null && stMod[1] <= 2048L, "MODERATE trim keeps <= 50% budget");

        that(NvNativeImageCache.nativeTrim(h, NvAbi.MEMORY_PRESSURE_BACKGROUND), "trim BACKGROUND succeeds");
        final long[] stBg = NvNativeImageCache.nativeStats(h);
        that(stBg != null && stBg[1] <= 1024L, "BACKGROUND trim keeps <= 25% budget");

        that(NvNativeImageCache.nativeTrim(h, NvAbi.MEMORY_PRESSURE_CRITICAL), "trim CRITICAL succeeds");
        final long[] stCrit = NvNativeImageCache.nativeStats(h);
        that(stCrit != null && stCrit[0] == 0L && stCrit[1] == 0L, "CRITICAL trim purges all entries");

        // 5. Destroy and null-handle safety.
        NvNativeImageCache.nativeDestroy(h);
        NvNativeImageCache.nativeDestroy(0L);
        that(!NvNativeImageCache.nativeTrim(0L, NvAbi.MEMORY_PRESSURE_CRITICAL), "null handle trim returns false");
        final long[] stNull = NvNativeImageCache.nativeStats(0L);
        that(stNull != null && stNull[0] == 0L && stNull[1] == 0L, "null handle stats returns zeros");

        System.out.println("android_image_cache_jni_test: " + passed + " checks passed, " + failed + " failed");
        System.exit(failed == 0 ? 0 : 1);
    }
}
