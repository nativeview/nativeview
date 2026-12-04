package dev.nve.modules.progress.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import dev.nve.android.TestScene
import dev.nve.compose.NveComposeComponentRegistry
import dev.nve.compose.NveSceneCapture
import dev.nve.compose.NveSceneState
import dev.nve.modules.progress.generated.NveProgressTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveProgressComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndDrawsDeterminateIndeterminateAndTimerIntervalProgress() {
        var nowS = 1025L
        val comp = NveProgressComposeComponent { nowS }
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val blue = packRgba(59, 130, 246, 255)

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 12f)
            .node(3, 1, 0f, 20f, 100f, 12f)
        val p = scene.table(NveProgressTables.Progress.KEY, NveProgressTables.Progress.WORDS)
        p.set(2, NveProgressTables.Progress.TIMER_START_S, 1000L)
            .set(2, NveProgressTables.Progress.TIMER_END_S, 1100L)
            .set(2, NveProgressTables.Progress.TINT, blue)
        p.set(3, NveProgressTables.Progress.INDETERMINATE, true)
            .set(3, NveProgressTables.Progress.TINT, blue)
        scene.primary(2, 0).primary(3, 0)

        NveSceneCapture.capture(scene.reader(), { null }, state, registry)
        val timerSnap = state[scene.id(2)]?.component as? NveProgressSnapshot
        val indetSnap = state[scene.id(3)]?.component as? NveProgressSnapshot
        assertNotNull(timerSnap)
        assertNotNull(indetSnap)

        val painter = comp.createPainter()
        // At t=1025 (25%): x=15 filled, x=60 track.
        val imgEarly = ImageBitmap(100, 12)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(imgEarly), Size(100f, 12f)) {
            painter.draw(this, timerSnap!!)
        }
        val pxEarly = imgEarly.toPixelMap()
        assertEquals(0xFF3B82F6.toInt(), pxEarly[15, 6].toArgb())
        assertEquals(51, pxEarly[60, 6].toArgb() ushr 24)

        // Advance clock to t=1080 (80%): x=60 now filled.
        nowS = 1080L
        val imgLate = ImageBitmap(100, 12)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(imgLate), Size(100f, 12f)) {
            painter.draw(this, timerSnap!!)
        }
        assertEquals(0xFF3B82F6.toInt(), imgLate.toPixelMap()[60, 6].toArgb())

        // Indeterminate: centered capsule filled at x=50, track at x=10 and x=90.
        val imgIndet = ImageBitmap(100, 12)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(imgIndet), Size(100f, 12f)) {
            painter.draw(this, indetSnap!!)
        }
        val pxIndet = imgIndet.toPixelMap()
        assertEquals(51, pxIndet[10, 6].toArgb() ushr 24)
        assertEquals(0xFF3B82F6.toInt(), pxIndet[50, 6].toArgb())
        assertEquals(51, pxIndet[90, 6].toArgb() ushr 24)
    }
}
