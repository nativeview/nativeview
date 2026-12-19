package io.github.nativeview.modules.image

import android.content.ComponentCallbacks2
import android.graphics.Bitmap
import android.widget.ImageView
import io.github.nativeview.android.ManualExecutor
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.generated.NvImageCachePolicy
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
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.lang.ref.WeakReference

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvAndroidBitmapCacheTest {
    @Test
    @Suppress("DEPRECATION")
    fun javaBitmapCacheQuantizesInSampleSizeAndTrimsUnderMemoryPressure() {
        assertEquals(128, NvBitmapCache.quantizeBucket(100))
        assertEquals(
            128,
            NvBitmapCache.computeTargetBucket(4000, 3000, 100, 75, NvMediaFitValues.ImageFit.CONTAIN),
        )
        assertEquals(
            0,
            NvBitmapCache.computeTargetBucket(200, 200, 48, 48, NvMediaFitValues.ImageFit.CONTAIN),
        )
        assertEquals(1, NvBitmapCache.calculateInSampleSize(256, 256, 48, 48))
        assertEquals(16, NvBitmapCache.calculateInSampleSize(4000, 3000, 128, 96))

        // 64x64 ARGB_8888 = 16 KiB each; 64 KiB budget retains 4 entries.
        val cache = NvBitmapCache(64 * 1024)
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
        assertNotNull(cache.getSync("post-clear", 64, 64, NvMediaFitValues.ImageFit.CONTAIN))
        cache.onLowMemory()
        assertNull(cache.getSync("post-clear", 64, 64, NvMediaFitValues.ImageFit.CONTAIN))
    }

    private fun writePng(width: Int, height: Int): String {
        val file = File.createTempFile("nv_android_img", ".png").apply { deleteOnExit() }
        val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bmp.eraseColor(0xFF336699.toInt())
        file.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return "file://" + file.absolutePath
    }

    @Test
    fun storeKeyAndOverBudgetPutFollowNaturalResolutionNotThumbnailSize() {
        val thumb = Bitmap.createBitmap(128, 96, Bitmap.Config.ARGB_8888)
        assertFalse(NvBitmapDecoder.Decoded(thumb, 4000, 3000).natural)
        assertEquals(
            "p#b128",
            NvBitmapCache.storeKey("p", NvBitmapDecoder.Decoded(thumb, 4000, 3000), 100, 75, NvMediaFitValues.ImageFit.CONTAIN),
        )
        assertTrue(NvBitmapDecoder.Decoded(thumb, 96, 128).natural)
        assertEquals(
            "p",
            NvBitmapCache.storeKey("p", NvBitmapDecoder.Decoded(thumb, 128, 96), 100, 75, NvMediaFitValues.ImageFit.CONTAIN),
        )
        assertFalse(NvBitmapCache(64 * 1024).put("big", Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888)))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun downscaledDecodeIsNotServedToLargerViews() {
        val url = writePng(1024, 768)
        val cache = NvBitmapCache(32 * 1024 * 1024)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val small = cache.lookupOrLoad(null, url, null, url, 100, 75, fit, false, null)
        assertNotNull(small)
        assertTrue(maxOf(small!!.width, small.height) < 1024)
        assertNull("thumbnail must not satisfy a 1080px view", cache.getSync(url, 1080, 810, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun failedDecodeRespectsRetryBackoffAcrossBucketsAndExpiresDeterministically() {
        var clock = 1_000L
        val gated = ManualExecutor()
        val cache = NvBitmapCache(32 * 1024 * 1024, gated) { clock }
        val missing = "file:///nonexistent_nv_test_image.png"
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        cache.lookupOrLoad(null, missing, null, missing, 64, 64, fit, true) {}
        assertEquals(1, gated.submitted)
        gated.settle()
        // Immediate retry within FAILED_DECODE_RETRY_MS (same or different bucket) must not enqueue.
        cache.lookupOrLoad(null, missing, null, missing, 64, 64, fit, true) {}
        cache.lookupOrLoad(null, missing, null, missing, 512, 512, fit, true) {}
        assertEquals("failure backoff must apply across buckets for the same srcKey", 1, gated.submitted)
        // Just before expiration: still backed off.
        clock += NvImageCachePolicy.FAILED_DECODE_RETRY_MS - 1L
        cache.lookupOrLoad(null, missing, null, missing, 64, 64, fit, true) {}
        assertEquals(1, gated.submitted)
        // At expiration: retries deterministically.
        clock += 1L
        cache.lookupOrLoad(null, missing, null, missing, 64, 64, fit, true) {}
        assertEquals("backoff expiration must allow retry", 2, gated.submitted)
        gated.settle()
        // Clearing also resets backoff immediately.
        cache.clear()
        cache.lookupOrLoad(null, missing, null, missing, 64, 64, fit, true) {}
        assertEquals(3, gated.submitted)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aPurgeMidDecodeAnswersTheFencedWaiterWithRequestAgain() {
        val url = writePng(2048, 1536)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val gated = ManualExecutor()
        val cache = NvBitmapCache(32 * 1024 * 1024, gated)
        val first = mutableListOf<Bitmap?>()
        val second = mutableListOf<Bitmap?>()
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { first += it }
        cache.clear()
        cache.lookupOrLoad(null, url, null, url, 300, 225, fit, true) { second += it }
        gated.settle()
        assertEquals(listOf<Bitmap?>(null), first)
        assertEquals(1, second.size)
        assertNotNull("the post-trim request delivers", second[0])
        assertNotNull(cache.getSync(url, 300, 225, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aParkedRequestBehindDeadOnesStillLoads() {
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val gated = ManualExecutor()
        val cache = NvBitmapCache(64 * 1024 * 1024, gated)
        val urls = (0 until 64).map { writePng(400, 300) }
        urls.forEach { cache.lookupOrLoad(null, it, null, it, 200, 150, fit, true) {} }
        val live = writePng(400, 300)
        var loaded: Bitmap? = null
        fun request() {
            cache.lookupOrLoad(null, live, null, live, 200, 150, fit, true) { b -> if (b != null) loaded = b else request() }
                ?.let { loaded = it }
        }
        request()
        repeat(80) { cache.lookupOrLoad(null, urls[0], null, urls[0], 200, 150, fit, true) {} }
        gated.settle()
        assertNotNull("a live parked request is never stranded behind dead ones", loaded)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun requestsBeforeDimensionsAreKnownShareOneDecode() {
        val url = writePng(1600, 900)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val gated = ManualExecutor()
        val cache = NvBitmapCache(32 * 1024 * 1024, gated)
        val delivered = mutableListOf<Bitmap?>()
        cache.lookupOrLoad(null, url, null, url, 200, 400, fit, true) { delivered += it }
        cache.lookupOrLoad(null, url, null, url, 600, 300, fit, true) { delivered += it }
        assertEquals("aspect-blind guesses must not split the first decode", 1, gated.submitted)
        gated.settle()
        assertEquals(2, delivered.size)
        assertNotNull(cache.getSync(url, 200, 400, fit))
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun overBudgetDecodeIsDeliveredButNotCached() {
        val url = writePng(2048, 1536)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val decodes = ManualExecutor()
        val tiny = NvBitmapCache(64 * 1024, decodes)
        val delivered = mutableListOf<Bitmap?>()
        tiny.lookupOrLoad(null, url, null, url, 1024, 768, fit, true) { delivered += it }
        decodes.settle()
        assertEquals(1, delivered.size)
        assertNotNull("a retained view must still get its bitmap", delivered[0])
        assertEquals(0, tiny.entryCount())
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun requestsBeyondTheQueueCapAreDeferredThenRetriedNeverDropped() {
        val decodes = ManualExecutor()
        val cache = NvBitmapCache(64 * 1024 * 1024, decodes)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val urls = (0 until 80).map { writePng(600, 400) }
        val bitmaps = arrayOfNulls<Bitmap>(urls.size)
        fun request(i: Int) {
            val immediate = cache.lookupOrLoad(null, urls[i], null, urls[i], 300, 200, fit, true) { b ->
                if (b != null) bitmaps[i] = b else request(i)
            }
            if (immediate != null) bitmaps[i] = immediate
        }
        urls.indices.forEach(::request)
        decodes.settle()
        assertTrue("every bound image eventually loads", bitmaps.all { it != null })
    }

    @Test
    @Suppress("DEPRECATION")
    fun componentCallbacksRegisterOncePerProcessAndUnregisterOnLastRelease() {
        val app = RuntimeEnvironment.getApplication()
        val cache = NvBitmapCache(1024 * 1024)
        val first = cache.registerComponentCallbacks(app)
        val second = cache.registerComponentCallbacks(app)
        cache.put("cb", Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888))
        val before = cache.currentGeneration()
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals("one OS trim purges once, not once per surface", before + 1, cache.currentGeneration())
        assertNull(cache.getSync("cb", 64, 64, NvMediaFitValues.ImageFit.CONTAIN))
        first.run()
        first.run()
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertEquals("still registered for the second surface", before + 2, cache.currentGeneration())
        second.run()
        cache.put("cb", Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888))
        app.onTrimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE)
        assertNotNull("unregistered callbacks must not trim", cache.getSync("cb", 64, 64, NvMediaFitValues.ImageFit.CONTAIN))
    }

    @Test
    fun pendingImageRequestHoldsViewSlotAndBinderOnlyWeakly() {
        val context = RuntimeEnvironment.getApplication()
        var binder: NvResourceViews? = NvResourceViews(context)
        var view: ImageView? = ImageView(context)
        var slot: NvResourceViews.ImageSlot? = NvResourceViews.ImageSlot(1, view)
        val request = NvResourceViews.ImageRequest(binder, view, slot, "k", null, "file:///missing.png", 10, 10, 0, 7, 1L)
        val viewRef = WeakReference(view)
        val slotRef = WeakReference(slot)
        val binderRef = WeakReference(binder)
        view = null
        slot = null
        binder = null
        val deadline = System.nanoTime() + 5_000_000_000L
        while ((viewRef.get() != null || slotRef.get() != null || binderRef.get() != null) && System.nanoTime() < deadline) {
            System.gc()
            Thread.sleep(10)
        }
        assertNull("the pending request must not pin the ImageView", viewRef.get())
        assertNull(slotRef.get())
        assertNull(binderRef.get())
        request.accept(null)
    }

    @Test
    fun httpFetchOffUiDiskCacheResizeMultiplierAndBucketAlignedPrefetch() {
        val ctx = RuntimeEnvironment.getApplication()
        NvDiskImageCache.shared(ctx)?.clear()

        // 512x512 solid PNG (> SMALL_ICON_NATURAL_THRESHOLD_PX so bucket quantization activates).
        val srcBmp = Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888).apply {
            eraseColor(0xFF10A0C8.toInt())
        }
        val pngOut = java.io.ByteArrayOutputStream()
        assertTrue(srcBmp.compress(Bitmap.CompressFormat.PNG, 100, pngOut))
        val pngBytes = pngOut.toByteArray()

        val hits = java.util.concurrent.atomic.AtomicInteger(0)
        val server = java.net.ServerSocket(0, 16, java.net.InetAddress.getByName("127.0.0.1"))
        val port = server.localPort
        val serverThread = Thread {
            repeat(5) {
                try {
                    server.accept().use { sock ->
                        val reader = sock.getInputStream().bufferedReader()
                        val reqLine = reader.readLine() ?: return@use
                        val path = reqLine.split(' ').getOrNull(1) ?: "/"
                        while (true) {
                            val hdr = reader.readLine() ?: break
                            if (hdr.isEmpty()) break
                        }
                        val out = sock.getOutputStream()
                        when (path) {
                            "/redirect.png" -> {
                                out.write("HTTP/1.1 302 Found\r\nLocation: /photo.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
                            }
                            "/photo.png" -> {
                                hits.incrementAndGet()
                                out.write("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: ${pngBytes.size}\r\nConnection: close\r\n\r\n".toByteArray())
                                out.write(pngBytes)
                            }
                            "/ssrf" -> {
                                out.write("HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
                            }
                            "/error.html" -> {
                                out.write("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html>no</html>".toByteArray())
                            }
                            else -> {
                                out.write("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
                            }
                        }
                        out.flush()
                    }
                } catch (_: Exception) {
                }
            }
        }
        serverThread.isDaemon = true
        serverThread.start()

        val directExec = java.util.concurrent.Executor { it.run() }
        NvBitmapCache(8 * 1024 * 1024, directExec).use { cache ->
            // SSRF file:// redirect and HTML error page are rejected cleanly.
            assertNull(cache.lookupOrLoad(ctx, "http://127.0.0.1:$port/ssrf", null, "http://127.0.0.1:$port/ssrf", 120, 120, NvMediaFitValues.ImageFit.CONTAIN, false, null))
            assertNull(cache.lookupOrLoad(ctx, "http://127.0.0.1:$port/error.html", null, "http://127.0.0.1:$port/error.html", 120, 120, NvMediaFitValues.ImageFit.CONTAIN, false, null))

            val url = "http://127.0.0.1:$port/redirect.png"
            cache.prefetch(ctx, url, 120, 120, NvMediaFitValues.ImageFit.CONTAIN, 1.0f)
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals("network fetched exactly once via 302 redirect", 1, hits.get())
            assertEquals("encoded PNG persisted to disk cache", 1, NvDiskImageCache.shared(ctx)!!.entryCount())

            val hit = cache.lookupOrLoadScaled(ctx, url, null, url, 120, 120, NvMediaFitValues.ImageFit.CONTAIN, 1.0f, false, null)
            assertNotNull("prefetched bucket must hit synchronously", hit)

            // Cold second cache requesting 2.0x resizeMultiplier hits disk cache with 0 network calls.
            NvBitmapCache(8 * 1024 * 1024, directExec).use { cache2 ->
                val zoomBmp = cache2.lookupOrLoadScaled(ctx, url, null, url, 120, 120, NvMediaFitValues.ImageFit.CONTAIN, 2.0f, false, null)
                assertNotNull("cold second cache must load 2x zoom bucket from disk cache", zoomBmp)
                assertEquals("disk cache avoided network round-trip", 1, hits.get())
            }
        }

        NvDiskImageCache.shared(ctx)?.clear()
        server.close()
    }

    @Test
    fun closeShutsDownOwnedExecutorWithoutClosingSharedCallerExecutor() {
        val owned = NvBitmapCache(1024 * 1024)
        assertFalse(owned.isOwnedExecutorShutdown())
        owned.close()
        assertTrue("owned private decode executor must shut down on close()", owned.isOwnedExecutorShutdown())

        val sharedExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val borrowing = NvBitmapCache(1024 * 1024, sharedExec)
            borrowing.close()
            assertFalse("caller-supplied shared executor must stay alive after close()", sharedExec.isShutdown)
            assertFalse(borrowing.isOwnedExecutorShutdown())
        } finally {
            sharedExec.shutdownNow()
        }
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun closeAndRejectingExecutorCleanUpInFlightPendingJobsAndDimensionsWithoutThrowing() {
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val url = writePng(512, 512)

        // 1. A rejecting executor rolls back inFlight and pendingJobs cleanly without crashing.
        val rejectingExec = java.util.concurrent.Executor {
            throw java.util.concurrent.RejectedExecutionException("pool closed")
        }
        val rejectingCache = NvBitmapCache(4 * 1024 * 1024, rejectingExec)
        val delivered = mutableListOf<Bitmap?>()
        assertNull(rejectingCache.lookupOrLoad(null, url, null, url, 128, 128, fit, true) { delivered += it })
        assertEquals("rejected execute must roll back inFlight", 0, rejectingCache.inFlightCount())
        assertEquals("rejected execute must roll back pendingJobs", 0, rejectingCache.pendingJobsCount())
        assertTrue(delivered.isEmpty())
        rejectingCache.close()

        // 2. Concurrent close() racing between inflightLock release and executor.execute() handles
        //    RejectedExecutionException cleanly and clears dimensions.
        lateinit var racingCache: NvBitmapCache
        var raceSubmitted = 0
        val racingExec = java.util.concurrent.Executor {
            raceSubmitted++
            racingCache.close()
            throw java.util.concurrent.RejectedExecutionException("closed mid-submit")
        }
        racingCache = NvBitmapCache(4 * 1024 * 1024, racingExec)
        assertNotNull(racingCache.lookupOrLoad(null, url, null, url, 128, 128, fit, false, null))
        assertTrue("sync decode populates dimensions cache", racingCache.dimensionsCount() > 0)

        val secondUrl = writePng(512, 512)
        assertNull(racingCache.lookupOrLoad(null, secondUrl, null, secondUrl, 128, 128, fit, true) {})
        assertEquals(1, raceSubmitted)
        assertEquals("close() must evict cached dimensions", 0, racingCache.dimensionsCount())
        assertEquals(0, racingCache.inFlightCount())
        assertEquals(0, racingCache.pendingJobsCount())

        // 3. Subsequent lookupOrLoad after close() returns null without invoking executor.
        assertNull(racingCache.lookupOrLoad(null, secondUrl, null, secondUrl, 128, 128, fit, true) {})
        assertEquals("closed cache must not submit further jobs", 1, raceSubmitted)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun rejectedExecuteWakesDeferredWaitersAndCloseSuppressesWorkerCallbacks() {
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val cap = NvImageCachePolicy.MAX_PENDING_DECODE_JOBS
        val queued = ArrayDeque<Runnable>()
        lateinit var cache: NvBitmapCache
        val deferredUrl = writePng(256, 256)
        val deferredSignals = mutableListOf<Bitmap?>()
        var submitCount = 0

        val flakyExec = java.util.concurrent.Executor { task ->
            submitCount++
            if (submitCount < cap) {
                queued.addLast(task)
            } else {
                // While this job holds the final slot (`pendingJobs == cap`), a concurrent caller
                // gets parked in `deferred`, then `execute(...)` rejects.
                cache.lookupOrLoad(null, deferredUrl, null, deferredUrl, 128, 128, fit, true) {
                    deferredSignals += it
                }
                throw java.util.concurrent.RejectedExecutionException("transient saturation")
            }
        }
        cache = NvBitmapCache(16 * 1024 * 1024, flakyExec)
        val fillUrls = (0 until cap).map { writePng(256, 256) }
        for (u in fillUrls) {
            cache.lookupOrLoad(null, u, null, u, 128, 128, fit, true) {}
        }
        assertEquals(cap - 1, cache.pendingJobsCount())
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(
            "RejectedExecutionException while !closed must wake stranded deferred waiters",
            listOf<Bitmap?>(null),
            deferredSignals,
        )
        cache.close()

        // Closing the cache before an in-flight worker completes must suppress posting callbacks.
        val gated = ManualExecutor()
        val closingCache = NvBitmapCache(8 * 1024 * 1024, gated)
        val url = writePng(512, 512)
        val postCloseDeliveries = mutableListOf<Bitmap?>()
        closingCache.lookupOrLoad(null, url, null, url, 128, 128, fit, true) {
            postCloseDeliveries += it
        }
        closingCache.close()
        gated.settle()
        assertTrue(
            "worker completing after close() must not deliver null or bitmap callbacks",
            postCloseDeliveries.isEmpty(),
        )

        // Closing the cache after worker completion while callback is queued on mainHandler must also suppress delivery.
        val rawQueued = ArrayDeque<Runnable>()
        val rawCache = NvBitmapCache(8 * 1024 * 1024) { rawQueued.addLast(it) }
        val queuedDeliveries = mutableListOf<Bitmap?>()
        rawCache.lookupOrLoad(null, url, null, url, 128, 128, fit, true) {
            queuedDeliveries += it
        }
        rawQueued.removeFirst().run()
        rawCache.close()
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue(
            "queued mainHandler callback must not fire after close()",
            queuedDeliveries.isEmpty(),
        )
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun encodedKeyByteBufferMatchesByteArrayAndInlineLookupSkipsDefensiveClone() {
        // 1. Zero-copy ByteBuffer key matches byte[] key identically (heap, sliced, and direct).
        val bmp = Bitmap.createBitmap(512, 512, Bitmap.Config.ARGB_8888).apply {
            eraseColor(0xFF4488CC.toInt())
        }
        val baos = java.io.ByteArrayOutputStream()
        assertTrue(bmp.compress(Bitmap.CompressFormat.PNG, 100, baos))
        // Pad after IEND to make payload 256 KiB so any defensive `.clone()` is unmistakable.
        val rawPng = baos.toByteArray()
        val payload = ByteArray(maxOf(256 * 1024, rawPng.size))
        System.arraycopy(rawPng, 0, payload, 0, rawPng.size)

        val expectedKey = NvBitmapCache.encodedKey(7, payload)
        val direct = java.nio.ByteBuffer.allocateDirect(payload.size + 8)
        direct.position(4)
        direct.put(payload)
        direct.position(4)
        direct.limit(4 + payload.size)
        assertEquals(expectedKey, NvBitmapCache.encodedKey(7, direct.slice()))

        // 2. Cold async miss + 10 inFlight dedup lookups must NOT clone `payload` (would be 11 * 256 KiB = 2.8 MiB).
        val gated = ManualExecutor()
        val cache = NvBitmapCache(16 * 1024 * 1024, gated)
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        val threadAllocBytes: () -> Long = run {
            try {
                val mf = Class.forName("java.lang.management.ManagementFactory")
                val mx = mf.getMethod("getThreadMXBean").invoke(null)
                val getter = mx.javaClass.getMethod("getThreadAllocatedBytes", Long::class.javaPrimitiveType)
                val tid = Thread.currentThread().id
                getter.isAccessible = true
                ({ (getter.invoke(mx, tid) as Long) })
            } catch (_: Throwable) {
                ({ -1L })
            }
        }
        val allocBefore = threadAllocBytes()
        val delivered = mutableListOf<Bitmap?>()
        repeat(11) {
            cache.lookupOrLoad(null, expectedKey, payload, null, 128, 128, fit, true) { delivered += it }
        }
        val allocAfter = threadAllocBytes()
        if (allocBefore >= 0L && allocAfter >= allocBefore) {
            val delta = allocAfter - allocBefore
            assertTrue(
                "lookupOrLoad must not clone 256 KiB inlineBytes (allocated $delta bytes across 11 calls)",
                delta < payload.size,
            )
        }
        assertEquals("inFlight dedup must enqueue exactly 1 decode job", 1, gated.submitted)
        gated.settle()
        assertEquals(11, delivered.size)
        assertTrue(delivered.all { it != null })
        cache.close()
    }
}
