package dev.nve.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** [NveSvgPainter] on real Skia pixels with the shared cross-host fixture. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveSvgPainterTest {
    private fun render(picture: ByteArray, w: Int, h: Int, tint: Int? = null): Pair<Boolean, (Int, Int) -> Int> {
        val image = ImageBitmap(w, h)
        var drawn = false
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(w.toFloat(), h.toFloat())) {
            drawn = NveSvgPainter().draw(this, picture, tint)
        }
        val px = image.toPixelMap()
        return drawn to { x, y -> px[x, y].toArgb() }
    }

    @Test
    fun paintsFillRulesCurvesStrokesAndMeetAspect() {
        val (drawn, px) = render(SvgFixture.picture, 100, 100)
        assertTrue(drawn)
        SvgFixture.check("compose 100x100", pixel = px)
        val (_, wide) = render(SvgFixture.picture, 200, 100)
        SvgFixture.check("compose 200x100", offsetX = 50, pixel = wide)
        assertEquals("letterbox stays empty", 0, wide(20, 20) ushr 24)
        val (_, doubled) = render(SvgFixture.picture, 200, 200)
        assertEquals("strokes scale with the picture", 0xFF0000FF.toInt(), doubled(50, 117))
        assertEquals(0, doubled(50, 127) ushr 24)
    }

    @Test
    fun tintRecolorsOnlyExistingPaints() {
        val (_, px) = render(SvgFixture.picture, 100, 100, SvgFixture.packTint(10, 120, 200))
        SvgFixture.check("compose tint", tintArgb = 0xFF0A78C8.toInt(), pixel = px)
    }

    @Test
    fun hostilePayloadsPaintNothing() {
        val good = SvgFixture.picture
        val unknownOp = good.copyOf().also { it[28] = 77 }
        for (bad in listOf(ByteArray(0), good.copyOf(good.size - 4), unknownOp, good + ByteArray(4))) {
            val (drawn, px) = render(bad, 20, 20)
            assertFalse(drawn)
            assertEquals(0, px(10, 10))
        }
    }
}
