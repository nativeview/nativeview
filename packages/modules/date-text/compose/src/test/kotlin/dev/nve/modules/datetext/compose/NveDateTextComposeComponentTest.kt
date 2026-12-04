package dev.nve.modules.datetext.compose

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
import dev.nve.modules.datetext.DateTextModel
import dev.nve.modules.datetext.generated.NveDateTextTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveDateTextComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndDrawsAllSixDateTextModes() {
        val nowS = 1_781_526_600L // 2026-06-15 12:30:00Z
        val comp = NveDateTextComposeComponent.fixedNow(nowS)
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 160f, 32f)
            .node(3, 1, 0f, 36f, 160f, 32f)
            .node(4, 1, 0f, 72f, 160f, 32f)
            .node(5, 1, 0f, 108f, 160f, 32f)
            .node(6, 1, 0f, 144f, 160f, 32f)
            .node(7, 1, 0f, 180f, 160f, 32f)
        scene.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, packRgba(255, 255, 255, 255))
            .set(1, NveTables.Typography.FONT_SIZE, 16f)
        val dt = scene.table(NveDateTextTables.DateText.KEY, NveDateTextTables.DateText.WORDS)
        val modes = listOf(
            NveDateTextTables.Values.DateTextMode.TIMER to (nowS + 65L),
            NveDateTextTables.Values.DateTextMode.BOUNDED_COUNTDOWN to (nowS + 90L),
            NveDateTextTables.Values.DateTextMode.RELATIVE to (nowS + 120L),
            NveDateTextTables.Values.DateTextMode.TIME to nowS,
            NveDateTextTables.Values.DateTextMode.DATE to nowS,
            NveDateTextTables.Values.DateTextMode.OFFSET to (nowS + 30L),
        )
        modes.forEachIndexed { idx, (mode, target) ->
            val node = 2 + idx
            dt.set(node, NveDateTextTables.DateText.TARGET_EPOCH_S, target)
                .set(node, NveDateTextTables.DateText.MODE, mode)
            scene.primary(node, 1)
        }

        NveSceneCapture.capture(scene.reader(), { null }, state, registry)
        val painter = comp.createPainter()
        val expectedTexts = listOf("1:05", "1:30", "2m", "12:30", "2026-06-15", "+30s")

        modes.indices.forEach { idx ->
            val snap = state[scene.id(2 + idx)]?.component as? NveDateTextSnapshot
            assertNotNull(snap)
            assertEquals(
                expectedTexts[idx],
                DateTextModel(snap!!.startEpochS, snap.targetEpochS, snap.mode, snap.fallback).formatAt(nowS),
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
    }
}
