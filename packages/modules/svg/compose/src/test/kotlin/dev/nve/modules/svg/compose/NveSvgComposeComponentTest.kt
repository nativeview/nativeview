package dev.nve.modules.svg.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import dev.nve.android.TestScene
import dev.nve.compose.NveComposeComponentRegistry
import dev.nve.compose.NveResource
import dev.nve.compose.NveSceneCapture
import dev.nve.compose.NveSceneState
import dev.nve.modules.svg.SvgFixture
import dev.nve.modules.svg.SvgPicture
import dev.nve.modules.svg.generated.NveSvgTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** [NveSvgPainter] and [NveSvgComposeComponent] on real Skia pixels with the shared cross-host fixture. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveSvgComposeComponentTest {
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
        val stroke = doubled(50, 117)
        assertEquals("black stroke", 0, stroke and 0xFFFFFF)
        assertTrue("stroke alpha ${stroke ushr 24}", kotlin.math.abs((stroke ushr 24) - 153) <= 3)
        assertEquals(0, doubled(50, 127) ushr 24)
    }

    @Test
    fun geometryOutsideTheNodeDoesNotSpill() {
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

    @Test
    fun componentCapturesImmutableSnapshotReusesBytesAndDrawsThroughPainter() {
        val comp = NveSvgComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val picBytes = SvgFixture.picture
        var resourceReads = 0
        val lookup = { id: Int ->
            resourceReads++
            if (id == 7) NveResource(SvgPicture.KIND, ByteBuffer.wrap(picBytes)) else null
        }
        fun scene(frameId: Long, tint: Int?): TestScene = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f)
            .also {
                val t = it.table(NveSvgTables.Svg.KEY, NveSvgTables.Svg.WORDS)
                it.set(t, 2, NveSvgTables.Svg.PICTURE, 7).primary(2, 0)
                if (tint != null) it.set(t, 2, NveSvgTables.Svg.TINT, tint)
            }

        NveSceneCapture.capture(scene(1, null).reader(), lookup, state, registry)
        val snap1 = state[0x1000002]?.component as? NveSvgSnapshot
        assertNotNull(snap1)
        assertEquals(1, resourceReads)

        // Frame 2: tint changes on the same resource -> picture bytes reused without re-reading resource.
        NveSceneCapture.capture(scene(2, SvgFixture.tint).also { it.dirty = intArrayOf(2) }.reader(), lookup, state, registry)
        val snap2 = state[0x1000002]?.component as? NveSvgSnapshot
        assertNotNull(snap2)
        assertEquals(1, resourceReads)
        assertSame(snap1!!.picture, snap2!!.picture)
        assertEquals(SvgFixture.tint, snap2.tint)

        val image = ImageBitmap(100, 100)
        val painter = comp.createPainter()
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(100f, 100f)) {
            painter.draw(this, snap2)
        }
        val px = image.toPixelMap()
        SvgFixture.check("compose component tint", tinted = true, pixel = { x, y -> px[x, y].toArgb() })
    }
}
