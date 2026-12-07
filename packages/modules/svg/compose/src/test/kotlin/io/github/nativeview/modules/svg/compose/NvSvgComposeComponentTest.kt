package io.github.nativeview.modules.svg.compose

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.svg.SvgFixture
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgTables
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

/** [NvSvgPainter] and [NvSvgComposeComponent] on real Skia pixels with the shared cross-host fixture. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvSvgComposeComponentTest {
    private fun render(picture: ByteArray, w: Int, h: Int, tint: Int? = null): Pair<Boolean, (Int, Int) -> Int> {
        val image = ImageBitmap(w, h)
        var drawn = false
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(w.toFloat(), h.toFloat())) {
            drawn = NvSvgPainter().draw(this, picture, tint)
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
            inset(10f) { drawn = NvSvgPainter().draw(this, b.array()) }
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
        val comp = NvSvgComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val picBytes = SvgFixture.picture
        var resourceReads = 0
        val lookup = { id: Int ->
            resourceReads++
            if (id == 7) NvResource(SvgPicture.KIND, ByteBuffer.wrap(picBytes)) else null
        }
        fun scene(frameId: Long, tint: Int?): TestScene = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f)
            .also {
                val t = it.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS)
                it.set(t, 2, NvSvgTables.Svg.PICTURE, 7).primary(2, 0)
                if (tint != null) it.set(t, 2, NvSvgTables.Svg.TINT, tint)
            }

        NvSceneCapture.capture(scene(1, null).reader(), lookup, state, registry)
        val snap1 = state[0x1000002]?.component as? NvSvgSnapshot
        assertNotNull(snap1)
        assertEquals(1, resourceReads)

        // Frame 2: tint changes on the same resource -> picture bytes reused without re-reading resource.
        NvSceneCapture.capture(scene(2, SvgFixture.tint).also { it.dirty = intArrayOf(2) }.reader(), lookup, state, registry)
        val snap2 = state[0x1000002]?.component as? NvSvgSnapshot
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

    @Test
    fun untintedInheritsTypographyColorAndTintInvariantProducesEqualSnapshots() {
        val comp = NvSvgComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()

        fun makeRect(flags: Int, fill: Int): ByteArray {
            val b = ByteBuffer.allocate(28 + 3 * 12 + 4 + 20).order(ByteOrder.LITTLE_ENDIAN)
            b.putInt(5).putInt(0).putInt(0).putFloat(0f).putFloat(0f).putFloat(10f).putFloat(10f)
            b.putInt(NvSvgPicture.OP_MOVE_TO).putFloat(0f).putFloat(0f)
            b.putInt(NvSvgPicture.OP_LINE_TO).putFloat(10f).putFloat(0f)
            b.putInt(NvSvgPicture.OP_LINE_TO).putFloat(10f).putFloat(10f)
            b.putInt(NvSvgPicture.OP_CLOSE)
            b.putInt(NvSvgPicture.OP_PAINT_PATH).putInt(flags).putInt(fill).putInt(0).putFloat(0f)
            return b.array()
        }
        val ccBytes = makeRect(NvSvgPicture.PAINT_FILL or NvSvgPicture.PAINT_FILL_CURRENT_COLOR, 0xFF shl 24)
        val fixedBytes = makeRect(NvSvgPicture.PAINT_FILL, SvgFixture.packTint(255, 0, 0))
        val lookup = { id: Int ->
            when (id) {
                10 -> NvResource(SvgPicture.KIND, ByteBuffer.wrap(ccBytes))
                11 -> NvResource(SvgPicture.KIND, ByteBuffer.wrap(fixedBytes))
                else -> null
            }
        }

        // Untinted currentColor inherits ancestor Typography.color.
        val inheritedGreen = SvgFixture.packTint(0, 200, 80)
        val s1 = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 0f, 0f, 40f, 40f)
            .also {
                val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
                it.set(typo, 2, NvTables.Typography.COLOR, inheritedGreen)
                val svg = it.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS)
                it.set(svg, 3, NvSvgTables.Svg.PICTURE, 10).primary(3, 1)
            }
        NvSceneCapture.capture(s1.reader(), lookup, state, registry)
        val ccSnap = state[0x1000003]?.component as? NvSvgSnapshot
        assertNotNull(ccSnap)
        assertTrue(ccSnap!!.hasCurrentColor)
        assertEquals(inheritedGreen, ccSnap.tint)

        // Tint-invariant picture produces equal snapshots across tint changes.
        val fixedState = NvSceneState()
        fun fixedScene(frameId: Long, tint: Int?): TestScene = TestScene(frameId = frameId, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .also {
                val svg = it.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS)
                it.set(svg, 2, NvSvgTables.Svg.PICTURE, 11).primary(2, 0)
                if (tint != null) it.set(svg, 2, NvSvgTables.Svg.TINT, tint)
            }
        NvSceneCapture.capture(fixedScene(1, null).reader(), lookup, fixedState, registry)
        val snapA = fixedState[0x1000002]?.component as? NvSvgSnapshot
        NvSceneCapture.capture(fixedScene(2, inheritedGreen).also { it.dirty = intArrayOf(2) }.reader(), lookup, fixedState, registry)
        val snapB = fixedState[0x1000002]?.component as? NvSvgSnapshot
        assertNotNull(snapA)
        assertFalse(snapA!!.hasCurrentColor)
        assertEquals(snapA, snapB)
    }
}
