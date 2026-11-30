package dev.nve.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.inset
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
import java.nio.ByteBuffer
import java.nio.ByteOrder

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
        // Strokes scale with the picture; the untinted `currentColor` stroke is black at 60 %.
        val stroke = doubled(50, 117)
        assertEquals("black stroke", 0, stroke and 0xFFFFFF)
        assertTrue("stroke alpha ${stroke ushr 24}", kotlin.math.abs((stroke ushr 24) - 153) <= 3)
        assertEquals(0, doubled(50, 127) ushr 24)
    }

    @Test
    fun geometryOutsideTheNodeDoesNotSpill() {
        // viewBox 0 0 10 10 filled by a square reaching 10 units past every edge, painted into a
        // 20x20 node inset by 10 px inside a 40x40 bitmap.
        val b = ByteBuffer.allocate(28 + 4 * 12 + 4 + 20).order(ByteOrder.LITTLE_ENDIAN)
        b.putInt(6).putInt(0).putInt(0).putFloat(0f).putFloat(0f).putFloat(10f).putFloat(10f)
        for ((op, x, y) in listOf(Triple(1, -10f, -10f), Triple(2, 20f, -10f), Triple(2, 20f, 20f), Triple(2, -10f, 20f))) {
            b.putInt(op).putFloat(x).putFloat(y)
        }
        b.putInt(5)
        b.putInt(6).putInt(1).putInt(SvgFixture.packTint(255, 0, 0)).putInt(0).putFloat(0f)
        val image = ImageBitmap(40, 40)
        var drawn = false
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(40f, 40f)) {
            inset(10f) { drawn = NveSvgPainter().draw(this, b.array()) }
        }
        assertTrue(drawn)
        val px = image.toPixelMap()
        assertEquals("inside the node", 0xFFFF0000.toInt(), px[20, 20].toArgb())
        assertEquals("inside the node edge", 0xFFFF0000.toInt(), px[10, 29].toArgb())
        for ((x, y) in listOf(5 to 20, 35 to 20, 20 to 5, 20 to 35, 9 to 9, 30 to 30, 0 to 0)) {
            assertEquals("($x,$y) outside the node stays untouched", 0, px[x, y].toArgb())
        }
    }

    @Test
    fun tintReachesOnlyCurrentColorPaints() {
        val (_, px) = render(SvgFixture.picture, 100, 100, SvgFixture.tint)
        SvgFixture.check("compose tint", tinted = true, pixel = px)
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
