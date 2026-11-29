package dev.nve.android

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import dev.nve.host.generated.NveTables
import android.os.Looper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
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

    private fun writePng(width: Int, height: Int): String {
        val file = File.createTempFile("nve_android_img", ".png").apply { deleteOnExit() }
        val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bmp.eraseColor(0xFF336699.toInt())
        file.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return "file://" + file.absolutePath
    }

    /** Idles the main looper until [done] or [timeoutMs] elapses (decodes run on real threads). */
    private fun awaitMain(timeoutMs: Long = 5_000L, done: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000L
        while (!done() && System.nanoTime() < deadline) {
            shadowOf(Looper.getMainLooper()).idle()
            Thread.sleep(5)
        }
        shadowOf(Looper.getMainLooper()).idle()
    }

    @Test
    fun storeKeyAndOverBudgetPutFollowNaturalResolutionNotThumbnailSize() {
        val thumb = Bitmap.createBitmap(128, 96, Bitmap.Config.ARGB_8888)
        assertFalse(NveBitmapCache.Decoded(thumb, 4000, 3000).natural)
        assertEquals("p#b128", NveBitmapCache.storeKey("p", 128, NveBitmapCache.Decoded(thumb, 4000, 3000)))
        assertTrue(NveBitmapCache.Decoded(thumb, 96, 128).natural)
        assertEquals("p", NveBitmapCache.storeKey("p", 128, NveBitmapCache.Decoded(thumb, 128, 96)))
        assertFalse(NveBitmapCache(64 * 1024).put("big", Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888)))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun downscaledDecodeIsNotServedToLargerViews() {
        val url = writePng(1024, 768)
        val cache = NveBitmapCache(32 * 1024 * 1024)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val small = cache.lookupOrLoad(null, url, null, url, 100, 75, fit, false, null)
        assertNotNull(small)
        assertTrue(maxOf(small!!.width, small.height) < 1024)
        assertNull("thumbnail must not satisfy a 1080px view", cache.getSync(url, 1080, 810, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun postTrimRequestIsNeverSwallowedAndOverBudgetNeverNotifies() {
        val url = writePng(2048, 1536)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val cache = NveBitmapCache(32 * 1024 * 1024)
        val ready = AtomicInteger()
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { ready.incrementAndGet() }
        cache.clear()
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { ready.incrementAndGet() }
        awaitMain { ready.get() >= 1 }
        assertEquals(1, ready.get())
        assertNotNull(cache.getSync(url, 300, 225, fit))

        val tiny = NveBitmapCache(64 * 1024)
        val wakes = AtomicInteger()
        tiny.lookupOrLoad(null, url, null, url, 1024, 768, fit, true) { wakes.incrementAndGet() }
        awaitMain(timeoutMs = 1_000L) { false }
        assertEquals(0, tiny.entryCount())
        assertEquals("over-budget decode must not notify", 0, wakes.get())
    }
}
