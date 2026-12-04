package dev.nve.modules.progress.compose

import android.os.Looper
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
import dev.nve.host.generated.NveTables
import dev.nve.modules.progress.generated.NveProgressTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveProgressComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndDrawsDeterminateCountsDownIndeterminateTimerIntervalAndTypographyDelta() {
        var nowS = 1025L
        val comp = NveProgressComposeComponent { nowS }
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val blue = packRgba(59, 130, 246, 255)
        val purple = packRgba(168, 85, 247, 255)
        val green = packRgba(16, 185, 129, 255)

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 12f) // timer interval with tint
            .node(3, 1, 0f, 20f, 100f, 12f) // indeterminate
            .node(4, 1, 0f, 40f, 100f, 12f) // determinate 50% with inherited typography color
            .node(5, 1, 0f, 60f, 100f, 12f) // countsDown 25% -> 75% filled with inherited typography color
        scene.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, purple)
        val p = scene.table(NveProgressTables.Progress.KEY, NveProgressTables.Progress.WORDS)
        p.set(2, NveProgressTables.Progress.TIMER_START_S, 1000L)
            .set(2, NveProgressTables.Progress.TIMER_END_S, 1100L)
            .set(2, NveProgressTables.Progress.TINT, blue)
        p.set(3, NveProgressTables.Progress.INDETERMINATE, true)
            .set(3, NveProgressTables.Progress.TINT, blue)
        p.set(4, NveProgressTables.Progress.VALUE, 50f)
            .set(4, NveProgressTables.Progress.TOTAL, 100f)
        p.set(5, NveProgressTables.Progress.VALUE, 25f)
            .set(5, NveProgressTables.Progress.TOTAL, 100f)
            .set(5, NveProgressTables.Progress.COUNTS_DOWN, true)
        scene.primary(2, 1).primary(3, 1).primary(4, 1).primary(5, 1)

        NveSceneCapture.capture(scene.reader(), { null }, state, registry)
        val timerSnap = state[scene.id(2)]?.component as? NveProgressSnapshot
        val indetSnap = state[scene.id(3)]?.component as? NveProgressSnapshot
        val detSnap = state[scene.id(4)]?.component as? NveProgressSnapshot
        val cdSnap = state[scene.id(5)]?.component as? NveProgressSnapshot
        assertNotNull(timerSnap); assertNotNull(indetSnap); assertNotNull(detSnap); assertNotNull(cdSnap)
        assertEquals(purple, detSnap!!.inheritedColorRgba)
        assertEquals(purple, cdSnap!!.inheritedColorRgba)

        val painter = comp.createPainter() as NveProgressComposeComponent.LiveProgressPainter
        fun render(snap: NveProgressSnapshot): ImageBitmap {
            val img = ImageBitmap(100, 12)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(100f, 12f)) {
                painter.draw(this, snap)
            }
            return img
        }

        // Timer interval: 25% at t=1025, 80% at t=1080.
        val pxEarly = render(timerSnap!!).toPixelMap()
        assertEquals(0xFF3B82F6.toInt(), pxEarly[15, 6].toArgb())
        assertEquals(51, pxEarly[60, 6].toArgb() ushr 24)
        nowS = 1080L
        assertEquals(0xFF3B82F6.toInt(), render(timerSnap).toPixelMap()[60, 6].toArgb())

        // Indeterminate: centered capsule filled at x=50, track at x=10 and x=90.
        val pxIndet = render(indetSnap!!).toPixelMap()
        assertEquals(51, pxIndet[10, 6].toArgb() ushr 24)
        assertEquals(0xFF3B82F6.toInt(), pxIndet[50, 6].toArgb())
        assertEquals(51, pxIndet[90, 6].toArgb() ushr 24)

        // Determinate 50% with inherited purple.
        val pxDet = render(detSnap).toPixelMap()
        assertEquals(0xFFA855F7.toInt(), pxDet[25, 6].toArgb())
        assertEquals(51, pxDet[75, 6].toArgb() ushr 24)

        // CountsDown 25% -> 75% filled with inherited purple.
        val pxCd = render(cdSnap).toPixelMap()
        assertEquals(0xFFA855F7.toInt(), pxCd[65, 6].toArgb())
        assertEquals(51, pxCd[90, 6].toArgb() ushr 24)

        // High #3: Ancestor-only Typography delta updates inherited color of clean node 4!
        val f2 = TestScene(frameId = 2L, epoch = 1).node(4, 1, 0f, 40f, 100f, 12f)
        f2.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, green)
            .dirtyOwners(f2.id(1))
        f2.table(NveProgressTables.Progress.KEY, NveProgressTables.Progress.WORDS)
            .set(4, NveProgressTables.Progress.VALUE, 50f)
            .set(4, NveProgressTables.Progress.TOTAL, 100f)
        f2.primary(4, 1)
        f2.dirty = intArrayOf()

        NveSceneCapture.capture(f2.reader(), { null }, state, registry)
        val detSnap2 = state[f2.id(4)]?.component as NveProgressSnapshot
        assertEquals(green, detSnap2.inheritedColorRgba)
        assertEquals(0xFF10B981.toInt(), render(detSnap2).toPixelMap()[25, 6].toArgb())
    }

    @Test
    fun liveComposePainterSchedulesForTimerIntervalPausesOnStaticAndCancelsCleanly() {
        var nowMs = 1_050_200L // 800ms to next wall-second boundary
        val comp = NveProgressComposeComponent({ nowMs }, liveClock = true)
        val painter = comp.createPainter() as NveProgressComposeComponent.LiveProgressPainter
        val blue = packRgba(59, 130, 246, 255)
        val liveSnap = NveProgressSnapshot(
            value = 0f, total = 1f, indeterminate = false, countsDown = false,
            timerStartS = 1000L, timerEndS = 1100L, hasTint = true, tintRgba = blue, inheritedColorRgba = blue,
        )
        val staticSnap = liveSnap.copy(timerStartS = 0L, timerEndS = 0L, value = 50f, total = 100f)

        fun drawSnap(snap: NveProgressSnapshot) {
            val img = ImageBitmap(100, 12)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(100f, 12f)) {
                painter.draw(this, snap)
            }
        }

        painter.onRemembered()
        drawSnap(liveSnap)
        assertTrue(painter.scheduled)
        assertEquals(0L, painter.tickState.longValue)

        nowMs += 799L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(799))
        assertEquals(0L, painter.tickState.longValue)

        nowMs += 1L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1))
        assertEquals(1L, painter.tickState.longValue)
        assertTrue(painter.scheduled)

        drawSnap(staticSnap)
        assertFalse("paused on static determinate bar", painter.scheduled)
        nowMs += 2000L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000))
        assertEquals(1L, painter.tickState.longValue)

        drawSnap(liveSnap)
        assertTrue(painter.scheduled)
        painter.onForgotten()
        assertFalse(painter.scheduled)
        nowMs += 2000L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000))
        assertEquals(1L, painter.tickState.longValue)

        painter.onRemembered()
        drawSnap(liveSnap)
        assertTrue(painter.scheduled)
        painter.onAbandoned()
        assertFalse(painter.scheduled)

        // withFixedNow never schedules ticks.
        val fixedPainter = NveProgressComposeComponent.withFixedNow(1050L)
            .createPainter() as NveProgressComposeComponent.LiveProgressPainter
        fixedPainter.onRemembered()
        val img = ImageBitmap(100, 12)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(100f, 12f)) {
            fixedPainter.draw(this, liveSnap)
        }
        assertFalse(fixedPainter.scheduled)
    }
}
