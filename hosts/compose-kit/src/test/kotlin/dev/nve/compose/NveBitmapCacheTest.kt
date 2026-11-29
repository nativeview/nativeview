package dev.nve.compose

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveBitmapCacheTest {
    @Test
    fun bucketQuantizationAndInSampleSizeRespectSmallIconThreshold() {
        assertEquals(0, NveBitmapCache.quantizeBucket(0))
        assertEquals(32, NveBitmapCache.quantizeBucket(1))
        assertEquals(128, NveBitmapCache.quantizeBucket(100))
        assertEquals(128, NveBitmapCache.quantizeBucket(128))
        assertEquals(192, NveBitmapCache.quantizeBucket(129))
        assertEquals(0, NveBitmapCache.quantizeBucket(5000))

        // 4000x3000 photo in 100x75 Contain box -> bucket 128
        assertEquals(
            128,
            NveBitmapCache.computeTargetBucket(4000, 3000, 100, 75, NveTables.Values.ImageFit.CONTAIN),
        )
        // Small icon (<= 256px) skips downscaling completely
        assertEquals(
            0,
            NveBitmapCache.computeTargetBucket(128, 128, 32, 32, NveTables.Values.ImageFit.CONTAIN),
        )
        // ImageFit.NONE never downscales
        assertEquals(
            0,
            NveBitmapCache.computeTargetBucket(4000, 3000, 100, 75, NveTables.Values.ImageFit.NONE),
        )

        // inSampleSize skips <= 256px and computes largest power-of-two >= target for large photos
        assertEquals(1, NveBitmapCache.calculateInSampleSize(128, 128, 32, 32))
        assertEquals(16, NveBitmapCache.calculateInSampleSize(4000, 3000, 128, 96))
    }

    @Test
    @Suppress("DEPRECATION")
    fun storeEnforcesByteBudgetAndTrimMemoryLevels() {
        // Each 64x64 ARGB_8888 bitmap = 16 KiB; 64 KiB budget holds 4 bitmaps.
        val store = NveBitmapCacheStore(64 * 1024)
        for (i in 0 until 8) {
            val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
            store.putForBucket("img-$i", NveBitmapCache.Decoded(bmp, 64, 64), 0)
        }
        assertTrue("LRU must respect maxBytes (${store.sizeBytes()})", store.sizeBytes() <= 64 * 1024)
        assertEquals(4, store.entryCount())

        store.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE)
        assertTrue(store.sizeBytes() <= 32 * 1024)

        store.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_BACKGROUND)
        assertTrue(store.sizeBytes() <= 16 * 1024)

        val genBefore = store.currentGeneration()
        store.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals(0, store.sizeBytes())
        assertEquals(0, store.entryCount())
        assertTrue(store.currentGeneration() > genBefore)

        val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        store.putForBucket("after-trim", NveBitmapCache.Decoded(bmp, 64, 64), 0)
        assertNotNull(store.getSync("after-trim", 64, 64, NveTables.Values.ImageFit.CONTAIN))
        store.onLowMemory()
        assertNull(store.getSync("after-trim", 64, 64, NveTables.Values.ImageFit.CONTAIN))
    }

    @Test
    @Suppress("DEPRECATION")
    fun componentCallbacksRegistrationTrimsSharedCacheAndUnregistersCleanly() {
        val app = RuntimeEnvironment.getApplication()
        NveBitmapCache.clear()
        val unregister = NveBitmapCache.registerComponentCallbacks(app)
        try {
            val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
            NveBitmapCache.defaultStore.putForBucket("cb-test", NveBitmapCache.Decoded(bmp, 64, 64), 0)
            assertNotNull(NveBitmapCache.getSync("cb-test", 64, 64, NveTables.Values.ImageFit.CONTAIN))
            app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
            assertNull(NveBitmapCache.getSync("cb-test", 64, 64, NveTables.Values.ImageFit.CONTAIN))
        } finally {
            unregister()
        }
        // After unregister, subsequent trim callbacks on Application must not crash.
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
    }

    @Test
    fun downscaledThumbnailsNeverOccupyTheNaturalKey() {
        val store = NveBitmapCacheStore(8 * 1024 * 1024)
        // A 4000x3000 photo decoded to a 128x96 thumbnail must not satisfy a 1080px request.
        val thumb = Bitmap.createBitmap(128, 96, Bitmap.Config.ARGB_8888)
        assertTrue(store.putForBucket("photo", NveBitmapCache.Decoded(thumb, 4000, 3000), 128))
        assertNull(store.getSync("photo", 1080, 810, NveTables.Values.ImageFit.CONTAIN))
        assertNotNull(store.getSync("photo", 100, 75, NveTables.Values.ImageFit.CONTAIN))
        // A genuinely natural decode (orientation-agnostic) satisfies every size.
        val icon = Bitmap.createBitmap(96, 128, Bitmap.Config.ARGB_8888)
        assertTrue(store.putForBucket("icon", NveBitmapCache.Decoded(icon, 128, 96), 128))
        assertNotNull(store.getSync("icon", 1080, 810, NveTables.Values.ImageFit.CONTAIN))
        // Over-budget bitmaps are rejected and reported as such.
        val tiny = NveBitmapCacheStore(64 * 1024)
        val big = Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888)
        assertFalse(tiny.putForBucket("big", NveBitmapCache.Decoded(big, 512, 512), 0))
    }
}
