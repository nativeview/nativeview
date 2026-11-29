package dev.nve.android

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveAndroidBitmapCacheTest {
    @Test
    @Suppress("DEPRECATION")
    fun javaBitmapCacheQuantizesInSampleSizeAndTrimsUnderMemoryPressure() {
        assertEquals(128, NveBitmapCache.quantizeBucket(100))
        assertEquals(
            128,
            NveBitmapCache.computeTargetBucket(4000, 3000, 100, 75, NveTables.Values.ImageFit.CONTAIN),
        )
        assertEquals(
            0,
            NveBitmapCache.computeTargetBucket(200, 200, 48, 48, NveTables.Values.ImageFit.CONTAIN),
        )
        assertEquals(1, NveBitmapCache.calculateInSampleSize(256, 256, 48, 48))
        assertEquals(16, NveBitmapCache.calculateInSampleSize(4000, 3000, 128, 96))

        // 64x64 ARGB_8888 = 16 KiB each; 64 KiB budget retains 4 entries.
        val cache = NveBitmapCache(64 * 1024)
        for (i in 0 until 6) {
            val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
            cache.put("k-$i", bmp)
        }
        assertTrue(cache.sizeBytes() <= 64 * 1024)
        assertEquals(4, cache.entryCount())

        cache.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE)
        assertTrue(cache.sizeBytes() <= 32 * 1024)

        cache.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_BACKGROUND)
        assertTrue(cache.sizeBytes() <= 16 * 1024)

        val genBefore = cache.currentGeneration()
        cache.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals(0, cache.sizeBytes())
        assertEquals(0, cache.entryCount())
        assertTrue(cache.currentGeneration() > genBefore)

        val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
        cache.put("post-clear", bmp)
        assertNotNull(cache.getSync("post-clear", 64, 64, NveTables.Values.ImageFit.CONTAIN))
        cache.onLowMemory()
        assertNull(cache.getSync("post-clear", 64, 64, NveTables.Values.ImageFit.CONTAIN))
    }
}
