package io.github.nativeview.modules.image.compose

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import io.github.nativeview.android.ManualExecutor
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.NvBitmapCache
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** `NvImageComposeComponent` state: a `src` swap never shows the old image; a bucket upgrade keeps a placeholder. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvImageStateTest {
    @get:Rule
    val compose = createComposeRule()

    private fun bmp() = Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888)

    @Test
    fun srcSwapClearsStaleBitmapAndBucketUpgradeKeepsPlaceholder() {
        var key by mutableStateOf("a")
        var bucket by mutableStateOf(128)
        var fit by mutableStateOf(NvMediaFitValues.ImageFit.CONTAIN)
        var cache by mutableStateOf(NvBitmapCache(4 * 1024 * 1024))
        val syncHits = mutableMapOf<Triple<String, Int, Int>, Bitmap>()
        val loads = mutableMapOf<Triple<String, Int, Int>, CompletableDeferred<Bitmap?>>()
        var shown: Bitmap? = null
        compose.setContent {
            val k = key
            val b = bucket
            val f = fit
            val c = cache
            shown = rememberKeyedBitmap(
                key = k,
                bucket = b,
                fit = f,
                cache = c,
                sync = { syncHits[Triple(k, b, f)] },
                load = { loads.getOrPut(Triple(k, b, f)) { CompletableDeferred() }.await() },
            )
        }

        val a128 = bmp()
        compose.waitForIdle()
        assertNull(shown)
        loads.getValue(Triple("a", 128, NvMediaFitValues.ImageFit.CONTAIN)).complete(a128)
        compose.waitForIdle()
        assertSame(a128, shown)

        bucket = 512
        compose.waitForIdle()
        assertSame(a128, shown)
        val a512 = bmp()
        loads.getValue(Triple("a", 512, NvMediaFitValues.ImageFit.CONTAIN)).complete(a512)
        compose.waitForIdle()
        assertSame(a512, shown)

        // Fit change re-triggers load while keeping same-key placeholder.
        fit = NvMediaFitValues.ImageFit.COVER
        compose.waitForIdle()
        assertSame(a512, shown)
        val aCover = bmp()
        loads.getValue(Triple("a", 512, NvMediaFitValues.ImageFit.COVER)).complete(aCover)
        compose.waitForIdle()
        assertSame(aCover, shown)

        key = "b"
        compose.waitForIdle()
        assertNull(shown)
        val b512 = bmp()
        loads.getValue(Triple("b", 512, NvMediaFitValues.ImageFit.COVER)).complete(b512)
        compose.waitForIdle()
        assertSame(b512, shown)

        val c512 = bmp()
        syncHits[Triple("c", 512, NvMediaFitValues.ImageFit.COVER)] = c512
        key = "c"
        compose.waitForIdle()
        assertSame(c512, shown)

        // Swapping cache instance re-runs sync lookup.
        val c512Other = bmp()
        syncHits[Triple("c", 512, NvMediaFitValues.ImageFit.COVER)] = c512Other
        cache = NvBitmapCache(4 * 1024 * 1024)
        compose.waitForIdle()
        assertSame(c512Other, shown)

        bucket = 1024
        compose.waitForIdle()
        assertSame(c512Other, shown)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aMemoryTrimDuringLoadIsRecoveredByRequestingAgain() {
        val file = File.createTempFile("nv_compose_img", ".png").apply { deleteOnExit() }
        val src = Bitmap.createBitmap(1600, 1200, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF2266AA.toInt()) }
        file.outputStream().use { src.compress(Bitmap.CompressFormat.PNG, 100, it) }
        val url = "file://" + file.absolutePath
        val decodes = ManualExecutor()
        val cache = NvBitmapCache(32 * 1024 * 1024, decodes)
        val context = RuntimeEnvironment.getApplication() as Context
        val fit = NvMediaFitValues.ImageFit.CONTAIN
        var shown: Bitmap? = null
        compose.setContent {
            shown = rememberKeyedBitmap(
                key = url,
                bucket = 512,
                fit = fit,
                cache = cache,
                sync = { cache.peekOrDecodeTiny(context, url, null, url, 400, 300, fit) },
                load = { cache.awaitBitmap(context, url, null, url, 400, 300, fit) },
            )
        }
        compose.waitForIdle()
        assertEquals(1, decodes.submitted)
        cache.clear()
        decodes.settle {
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        assertEquals("the fenced decode is skipped, the re-request decodes", 2, decodes.submitted)
        assertNotNull(shown)
    }
}
