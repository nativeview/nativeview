package io.github.nativeview.modules.datetext.compose

import android.os.Looper
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.datetext.DateTextModel
import io.github.nativeview.modules.datetext.generated.NvDateTextTables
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
class NvDateTextComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndDrawsAllSixModesTypographyDeltaAndExtremes() {
        val nowS = 1_781_526_600L // 2026-06-15 12:30:00Z
        val comp = NvDateTextComposeComponent.withFixedNow(nowS)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val white = packRgba(255, 255, 255, 255)
        val green = packRgba(16, 185, 129, 255)

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 160f, 32f)
            .node(3, 1, 0f, 36f, 160f, 32f)
            .node(4, 1, 0f, 72f, 160f, 32f)
            .node(5, 1, 0f, 108f, 160f, 32f)
            .node(6, 1, 0f, 144f, 160f, 32f)
            .node(7, 1, 0f, 180f, 160f, 32f)
            .node(8, 1, 0f, 216f, 160f, 32f) // fallback
            .node(9, 1, 0f, 252f, 160f, 32f) // negative epoch
            .node(10, 1, 0f, 288f, 160f, 32f) // Long.MIN_VALUE
        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, white)
            .set(1, NvTables.Typography.FONT_SIZE, 16f)
            .set(1, NvTables.Typography.FONT_WEIGHT, 700)
            .set(1, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.ITALIC)
            .set(1, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER)
            .set(1, NvTables.Typography.LETTER_SPACING, 1.5f)
        val dt = scene.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS)
        val modes = listOf(
            NvDateTextTables.Values.DateTextMode.TIMER to (nowS + 65L),
            NvDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN to (nowS + 90L),
            NvDateTextTables.Values.DateTextMode.RELATIVE to (nowS + 120L),
            NvDateTextTables.Values.DateTextMode.TIME to nowS,
            NvDateTextTables.Values.DateTextMode.DATE to nowS,
            NvDateTextTables.Values.DateTextMode.OFFSET to (nowS + 30L),
        )
        modes.forEachIndexed { idx, (mode, target) ->
            val node = 2 + idx
            dt.set(node, NvDateTextTables.DateText.TARGET_EPOCH_S, target)
                .set(node, NvDateTextTables.DateText.MODE, mode)
            scene.primary(node, 1)
        }
        dt.set(8, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER)
            .set(8, NvDateTextTables.DateText.FALLBACK, "Idle")
        dt.set(9, NvDateTextTables.DateText.TARGET_EPOCH_S, -1L)
            .set(9, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE)
        dt.set(10, NvDateTextTables.DateText.TARGET_EPOCH_S, Long.MIN_VALUE)
            .set(10, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE)
        scene.primary(8, 1).primary(9, 1).primary(10, 1)

        NvSceneCapture.capture(scene.reader(), { null }, state, registry)
        val painter = comp.createPainter() as NvDateTextComposeComponent.LiveDateTextPainter
        val expectedTexts = listOf("1:05", "1:30", "2m", "12:30", "2026-06-15", "+30s", "Idle", "1969-12-31")

        expectedTexts.indices.forEach { idx ->
            val snap = state[scene.id(2 + idx)]?.component as? NvDateTextSnapshot
            assertNotNull(snap)
            assertEquals(700, snap!!.fontWeight)
            assertTrue(snap.italic)
            assertEquals(NvTables.Values.TextAlign.CENTER, snap.textAlign)
            assertEquals(1.5f, snap.letterSpacingDp, 1e-4f)
            assertEquals(
                expectedTexts[idx],
                DateTextModel(snap.startEpochS, snap.targetEpochS, snap.mode, snap.fallback).formatAt(nowS),
            )
            val img = ImageBitmap(160, 32)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(160f, 32f)) {
                painter.draw(this, snap)
            }
            val pm = img.toPixelMap()
            var nonZero = 0
            for (y in 0 until 32) {
                for (x in 0 until 160) {
                    if ((pm[x, y].toArgb() ushr 24) != 0) nonZero++
                }
            }
            assertTrue("mode $idx painted non-empty glyphs", nonZero > 20)
        }
        assertFalse("withFixedNow never schedules 1Hz tick", painter.scheduled)

        val minSnap = state[scene.id(10)]?.component as NvDateTextSnapshot
        assertTrue(DateTextModel(minSnap.startEpochS, minSnap.targetEpochS, minSnap.mode, minSnap.fallback).formatAt(nowS).startsWith("-"))

        // High #3: Ancestor-only Typography delta (dirty = empty, ONLY typo.dirtyOwners(root)) updates snapshots!
        val f2 = TestScene(frameId = 2L, epoch = 1).node(2, 1, 0f, 0f, 160f, 32f)
        f2.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, green)
            .set(1, NvTables.Typography.FONT_SIZE, 22f)
            .set(1, NvTables.Typography.FONT_WEIGHT, 500)
            .set(1, NvTables.Typography.FONT_STYLE, NvTables.Values.FontStyle.NORMAL)
            .set(1, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.END)
            .set(1, NvTables.Typography.LETTER_SPACING, 3f)
            .dirtyOwners(f2.id(1))
        f2.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS)
            .set(2, NvDateTextTables.DateText.TARGET_EPOCH_S, nowS + 65L)
            .set(2, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.TIMER)
        f2.primary(2, 1)
        f2.dirty = intArrayOf()

        NvSceneCapture.capture(f2.reader(), { null }, state, registry)
        val snap2 = state[f2.id(2)]?.component as NvDateTextSnapshot
        assertEquals(green, snap2.colorRgba)
        assertEquals(22f, snap2.fontSizeDp, 1e-4f)
        assertEquals(500, snap2.fontWeight)
        assertFalse(snap2.italic)
        assertEquals(NvTables.Values.TextAlign.END, snap2.textAlign)
        assertEquals(3f, snap2.letterSpacingDp, 1e-4f)
    }

    @Test
    fun liveComposePainterSchedulesAtBoundaryPausesOnStaticAndCancelsOnForgottenAndAbandoned() {
        var nowMs = 1_781_526_600_400L // 600ms to next wall-second boundary
        val comp = NvDateTextComposeComponent({ nowMs }, liveClock = true)
        val painter = comp.createPainter() as NvDateTextComposeComponent.LiveDateTextPainter
        val white = packRgba(255, 255, 255, 255)
        val liveSnap = NvDateTextSnapshot(
            startEpochS = 0L, targetEpochS = 1_781_526_700L, mode = DateTextModel.Mode.TIMER,
            fallback = "", colorRgba = white, fontSizeDp = 16f, fontWeight = 400, italic = false,
            textAlign = NvTables.Values.TextAlign.START, letterSpacingDp = 0f,
        )
        val staticSnap = liveSnap.copy(mode = DateTextModel.Mode.DATE)

        fun drawSnap(snap: NvDateTextSnapshot) {
            val img = ImageBitmap(120, 24)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(120f, 24f)) {
                painter.draw(this, snap)
            }
        }

        painter.onRemembered()
        assertFalse("idle before first live draw", painter.scheduled)

        drawSnap(liveSnap)
        assertTrue("live draw schedules 1Hz tick", painter.scheduled)
        assertEquals(0L, painter.tickState.longValue)

        nowMs += 599L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(599))
        assertEquals(0L, painter.tickState.longValue)

        nowMs += 1L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1))
        assertEquals(1L, painter.tickState.longValue)
        // Standalone CanvasDrawScope tests do not run Compose's draw invalidation automatically;
        // trigger the redraw that `tickState` invalidates so the painter rearms its next deadline.
        drawSnap(liveSnap)
        assertTrue("rescheduled for next second", painter.scheduled)

        // Switching to static DATE pauses scheduling.
        drawSnap(staticSnap)
        assertFalse("paused when static", painter.scheduled)
        nowMs += 2000L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000))
        assertEquals(1L, painter.tickState.longValue)

        // Switching back to live resumes, then onForgotten cancels cleanly.
        drawSnap(liveSnap)
        assertTrue(painter.scheduled)
        painter.onForgotten()
        assertFalse(painter.scheduled)
        nowMs += 2000L
        Shadows.shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2000))
        assertEquals(1L, painter.tickState.longValue)

        // onAbandoned also cancels cleanly.
        painter.onRemembered()
        drawSnap(liveSnap)
        assertTrue(painter.scheduled)
        painter.onAbandoned()
        assertFalse(painter.scheduled)
    }
}
