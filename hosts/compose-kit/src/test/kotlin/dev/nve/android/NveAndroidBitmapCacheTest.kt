package dev.nve.android

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import dev.nve.host.generated.NveTables
import android.os.Looper
import android.widget.ImageView
import dev.nve.host.SceneSemantics
import org.robolectric.RuntimeEnvironment
import java.lang.ref.WeakReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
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
        warmNativeDecoderOnMainThread(file)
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
        assertEquals("p#b128", NveBitmapCache.storeKey("p", NveBitmapCache.Decoded(thumb, 4000, 3000), 100, 75, NveTables.Values.ImageFit.CONTAIN))
        assertTrue(NveBitmapCache.Decoded(thumb, 96, 128).natural)
        assertEquals("p", NveBitmapCache.storeKey("p", NveBitmapCache.Decoded(thumb, 128, 96), 100, 75, NveTables.Values.ImageFit.CONTAIN))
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
    fun aPurgeMidDecodeAnswersTheFencedWaiterWithRequestAgain() {
        val url = writePng(2048, 1536)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val gated = GatedExecutor()
        val cache = NveBitmapCache(32 * 1024 * 1024, gated)
        val first = mutableListOf<Bitmap?>()
        val second = mutableListOf<Bitmap?>()
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { first += it }
        cache.clear()  // lands while the first decode is gated
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { second += it }
        gated.open()
        awaitMain { first.isNotEmpty() && second.isNotEmpty() }
        assertEquals(listOf<Bitmap?>(null), first)
        assertEquals(1, second.size)
        assertNotNull("the post-trim request delivers", second[0])
        assertNotNull(cache.getSync(url, 300, 225, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aParkedRequestBehindDeadOnesStillLoads() {
        val fit = NveTables.Values.ImageFit.CONTAIN
        val gated = GatedExecutor()
        val cache = NveBitmapCache(64 * 1024 * 1024, gated)
        val urls = (0 until 64).map { writePng(400, 300) }
        urls.forEach { cache.lookupOrLoad(null, it, null, it, 200, 150, fit, true) {} }  // fill the queue
        val live = writePng(400, 300)
        var loaded: Bitmap? = null
        fun request() {
            cache.lookupOrLoad(null, live, null, live, 200, 150, fit, true) { b -> if (b != null) loaded = b else request() }
                ?.let { loaded = it }
        }
        request()  // parked first...
        repeat(80) { cache.lookupOrLoad(null, urls[0], null, urls[0], 200, 150, fit, true) {} }  // ...then dead ones above it
        gated.open()
        awaitMain(timeoutMs = 20_000L) { loaded != null }
        assertNotNull("a live parked request is never stranded behind dead ones", loaded)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun requestsBeforeDimensionsAreKnownShareOneDecode() {
        val url = writePng(1600, 900)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val gated = GatedExecutor()
        val cache = NveBitmapCache(32 * 1024 * 1024, gated)
        val delivered = mutableListOf<Bitmap?>()
        cache.lookupOrLoad(null, url, null, url, 200, 400, fit, true) { delivered += it }
        cache.lookupOrLoad(null, url, null, url, 600, 300, fit, true) { delivered += it }
        assertEquals("aspect-blind guesses must not split the first decode", 1, gated.submitted.get())
        gated.open()
        awaitMain { delivered.size == 2 }
        // Natural size is now known: the 200x400 box resolves to the aspect-aware bucket directly.
        assertNotNull(cache.getSync(url, 200, 400, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun overBudgetDecodeIsDeliveredButNotCached() {
        val url = writePng(2048, 1536)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val tiny = NveBitmapCache(64 * 1024)
        val delivered = mutableListOf<Bitmap?>()
        tiny.lookupOrLoad(null, url, null, url, 1024, 768, fit, true) { delivered += it }
        awaitMain { delivered.isNotEmpty() }
        assertEquals(1, delivered.size)
        assertNotNull("a retained view must still get its bitmap", delivered[0])
        assertEquals(0, tiny.entryCount())
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun requestsBeyondTheQueueCapAreDeferredThenRetriedNeverDropped() {
        val cache = NveBitmapCache(64 * 1024 * 1024)
        val fit = NveTables.Values.ImageFit.CONTAIN
        val urls = (0 until 80).map { writePng(600, 400) }
        val bitmaps = arrayOfNulls<Bitmap>(urls.size)
        fun request(i: Int) {
            val immediate = cache.lookupOrLoad(null, urls[i], null, urls[i], 300, 200, fit, true) { b ->
                if (b != null) bitmaps[i] = b else request(i)  // "request again"
            }
            if (immediate != null) bitmaps[i] = immediate
        }
        urls.indices.forEach(::request)
        awaitMain(timeoutMs = 20_000L) { bitmaps.all { it != null } }
        assertTrue("every bound image eventually loads", bitmaps.all { it != null })
    }

    @Test
    @Suppress("DEPRECATION")
    fun componentCallbacksRegisterOncePerProcessAndUnregisterOnLastRelease() {
        val app = RuntimeEnvironment.getApplication()
        val cache = NveBitmapCache(1024 * 1024)
        val first = cache.registerComponentCallbacks(app)
        val second = cache.registerComponentCallbacks(app)  // a second surface
        cache.put("cb", Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888))
        val before = cache.currentGeneration()
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals("one OS trim purges once, not once per surface", before + 1, cache.currentGeneration())
        assertNull(cache.getSync("cb", 64, 64, NveTables.Values.ImageFit.CONTAIN))
        first.run()
        first.run()  // idempotent
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals("still registered for the second surface", before + 2, cache.currentGeneration())
        second.run()
        cache.put("cb", Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888))
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertNotNull("unregistered callbacks must not trim", cache.getSync("cb", 64, 64, NveTables.Values.ImageFit.CONTAIN))
    }

    @Test
    fun pendingImageRequestHoldsViewNodeAndBinderOnlyWeakly() {
        val context = RuntimeEnvironment.getApplication()
        var binder: NveResourceViews? = NveResourceViews(context, 1f)
        var view: ImageView? = ImageView(context)
        var node: NveViewNode? = NveViewNode(1, SceneSemantics.Kind.IMAGE, view, null, 0)
        val request = NveResourceViews.ImageRequest(binder, view, node, "k", null, "file:///missing.png", 10, 10, 0, 7, 1L)
        val viewRef = WeakReference(view)
        val nodeRef = WeakReference(node)
        val binderRef = WeakReference(binder)
        view = null
        node = null
        binder = null
        val deadline = System.nanoTime() + 5_000_000_000L
        while ((viewRef.get() != null || nodeRef.get() != null || binderRef.get() != null) && System.nanoTime() < deadline) {
            System.gc()
            Thread.sleep(10)
        }
        assertNull("the pending request must not pin the ImageView", viewRef.get())
        assertNull(nodeRef.get())
        assertNull(binderRef.get())
        request.accept(null)  // a late delivery after collection is a no-op
    }

    /**
     * Robolectric's native graphics runtime aborts the JVM (`JniConstants: Class not found
     * java/nio/...`) when its first image decode races on background threads (docs/UPSTREAM.md):
     * decode once on the main thread before any worker does.
     */
    private fun warmNativeDecoderOnMainThread(file: File) {
        if (warmed) return
        warmed = true
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file))
        BitmapFactory.decodeFile(file.absolutePath)
    }

    private var warmed = false

    /** Runs decodes on real threads, but only once [open] is called. */
    private class GatedExecutor : Executor {
        private val gate = CountDownLatch(1)
        private val pool = Executors.newFixedThreadPool(4)
        val submitted = AtomicInteger()

        override fun execute(command: Runnable) {
            submitted.incrementAndGet()
            pool.execute {
                gate.await()
                command.run()
            }
        }

        fun open() = gate.countDown()
    }
}
