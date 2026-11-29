package dev.nve.compose

import android.content.Context
import android.graphics.Bitmap
import android.os.Looper
import org.robolectric.Shadows.shadowOf
import org.robolectric.RuntimeEnvironment
import dev.nve.android.NveBitmapCache
import dev.nve.host.generated.NveTables
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import org.junit.Assert.assertNotNull
import org.robolectric.annotation.GraphicsMode
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** `NveImageContent` state: a `src` swap never shows the old image; a bucket upgrade keeps a placeholder. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NveImageStateTest {
    @get:Rule
    val compose = createComposeRule()

    private fun bmp() = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)

    @Test
    fun srcSwapClearsStaleBitmapAndBucketUpgradeKeepsPlaceholder() {
        var key by mutableStateOf("a")
        var bucket by mutableStateOf(128)
        val syncHits = mutableMapOf<Pair<String, Int>, Bitmap>()
        val loads = mutableMapOf<Pair<String, Int>, CompletableDeferred<Bitmap?>>()
        var shown: Bitmap? = null
        compose.setContent {
            val k = key
            val b = bucket
            shown = rememberKeyedBitmap(
                key = k,
                bucket = b,
                sync = { syncHits[k to b] },
                load = { loads.getOrPut(k to b) { CompletableDeferred() }.await() },
            )
        }

        val a128 = bmp()
        compose.waitForIdle()
        assertNull(shown)
        loads.getValue("a" to 128).complete(a128)
        compose.waitForIdle()
        assertSame(a128, shown)

        // Same src, sharper bucket: keep drawing the 128 bitmap until the 512 one lands.
        bucket = 512
        compose.waitForIdle()
        assertSame(a128, shown)
        val a512 = bmp()
        loads.getValue("a" to 512).complete(a512)
        compose.waitForIdle()
        assertSame(a512, shown)

        // New src: the previous image must disappear immediately, then the new one shows.
        key = "b"
        compose.waitForIdle()
        assertNull(shown)
        val b512 = bmp()
        loads.getValue("b" to 512).complete(b512)
        compose.waitForIdle()
        assertSame(b512, shown)

        // Synchronous cache hit for another src shows on the very first frame.
        val c512 = bmp()
        syncHits["c" to 512] = c512
        key = "c"
        compose.waitForIdle()
        assertSame(c512, shown)

        // Swapping back to a src whose bitmap was only ever a sync hit still upgrades cleanly.
        bucket = 1024
        compose.waitForIdle()
        assertSame(c512, shown)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aMemoryTrimDuringLoadIsRecoveredByRequestingAgain() {
        val file = File.createTempFile("nve_compose_img", ".png").apply { deleteOnExit() }
        val src = Bitmap.createBitmap(1600, 1200, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF2266AA.toInt()) }
        file.outputStream().use { src.compress(Bitmap.CompressFormat.PNG, 100, it) }
        // Warm Robolectric's native decoder on the main thread first (docs/UPSTREAM.md).
        android.graphics.ImageDecoder.decodeBitmap(android.graphics.ImageDecoder.createSource(file))
        val url = "file://" + file.absolutePath
        val gate = CountDownLatch(1)
        val pool = Executors.newFixedThreadPool(2)
        val cache = NveBitmapCache(32 * 1024 * 1024) { task -> pool.execute { gate.await(); task.run() } }
        val context = RuntimeEnvironment.getApplication() as Context
        val fit = NveTables.Values.ImageFit.CONTAIN
        var shown: Bitmap? = null
        compose.setContent {
            shown = rememberKeyedBitmap(
                key = url,
                bucket = 512,
                sync = { cache.peekOrDecodeTiny(context, url, null, url, 400, 300, fit) },
                load = { cache.awaitBitmap(context, url, null, url, 400, 300, fit) },
            )
        }
        compose.waitForIdle()  // the load is enqueued and its decode is gated
        cache.clear()  // Critical trim mid-decode: the fenced load must re-request
        gate.countDown()
        // Decodes finish on real threads and answer via the main looper: pump both until delivery.
        val deadline = System.nanoTime() + 10_000_000_000L
        while (shown == null && System.nanoTime() < deadline) {
            shadowOf(Looper.getMainLooper()).idle()
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
            Thread.sleep(10)
        }
        assertNotNull(shown)
    }
}
