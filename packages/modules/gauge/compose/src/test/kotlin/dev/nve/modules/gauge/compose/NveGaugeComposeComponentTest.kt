package dev.nve.modules.gauge.compose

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
import dev.nve.modules.gauge.generated.NveGaugeTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveGaugeComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndRendersAllFourStylesTypographyDeltaDetachAndFullSync() {
        val comp = NveGaugeComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val inheritedGreen = packRgba(16, 185, 129, 255)
        val inheritedBlue = packRgba(59, 130, 246, 255)
        val tintRed = packRgba(239, 68, 68, 255)

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 80f, 80f) // CIRCULAR
            .node(3, 1, 0f, 90f, 100f, 16f) // LINEAR
            .node(4, 1, 90f, 0f, 80f, 80f) // CIRCULAR_CAPACITY
            .node(5, 1, 90f, 90f, 100f, 16f) // LINEAR_CAPACITY
        scene.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, inheritedGreen)
        val gauge = scene.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS)
        gauge.set(2, NveGaugeTables.Gauge.VALUE, 50f)
            .set(2, NveGaugeTables.Gauge.MIN, 0f)
            .set(2, NveGaugeTables.Gauge.MAX, 100f)
            .set(2, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR)
            .set(2, NveGaugeTables.Gauge.VALUE_TEXT, "50%")
        gauge.set(3, NveGaugeTables.Gauge.VALUE, 60f)
            .set(3, NveGaugeTables.Gauge.MIN, 0f)
            .set(3, NveGaugeTables.Gauge.MAX, 100f)
            .set(3, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.LINEAR)
            .set(3, NveGaugeTables.Gauge.TINT, tintRed)
        gauge.set(4, NveGaugeTables.Gauge.VALUE, 70f)
            .set(4, NveGaugeTables.Gauge.MIN, 0f)
            .set(4, NveGaugeTables.Gauge.MAX, 100f)
            .set(4, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY)
            .set(4, NveGaugeTables.Gauge.VALUE_TEXT, "70%")
        gauge.set(5, NveGaugeTables.Gauge.VALUE, 40f)
            .set(5, NveGaugeTables.Gauge.MIN, 0f)
            .set(5, NveGaugeTables.Gauge.MAX, 100f)
            .set(5, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.LINEAR_CAPACITY)
            .set(5, NveGaugeTables.Gauge.TINT, tintRed)
        scene.primary(2, 1).primary(3, 1).primary(4, 1).primary(5, 1)

        NveSceneCapture.capture(scene.reader(), { null }, state, registry)
        val circSnap = state[scene.id(2)]?.component as? NveGaugeSnapshot
        val linSnap = state[scene.id(3)]?.component as? NveGaugeSnapshot
        val circCapSnap = state[scene.id(4)]?.component as? NveGaugeSnapshot
        val linCapSnap = state[scene.id(5)]?.component as? NveGaugeSnapshot
        assertNotNull(circSnap); assertNotNull(linSnap); assertNotNull(circCapSnap); assertNotNull(linCapSnap)
        assertTrue(circSnap!!.circular)
        assertFalse(linSnap!!.circular)
        assertTrue(circCapSnap!!.circular)
        assertFalse(linCapSnap!!.circular)
        assertEquals(inheritedGreen, circSnap.inheritedColorRgba)

        val painter = comp.createPainter()
        fun render(snap: NveGaugeSnapshot, w: Int, h: Int): ImageBitmap {
            val img = ImageBitmap(w, h)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(w.toFloat(), h.toFloat())) {
                painter.draw(this, snap)
            }
            return img
        }

        assertEquals(0xFF10B981.toInt(), render(circSnap, 80, 80).toPixelMap()[40, 6].toArgb())
        assertEquals(0xFF10B981.toInt(), render(circCapSnap, 80, 80).toPixelMap()[40, 6].toArgb())

        val lpx = render(linSnap, 100, 16).toPixelMap()
        assertEquals(0xFFEF4444.toInt(), lpx[20, 8].toArgb())
        assertEquals(51, lpx[85, 8].toArgb() ushr 24)

        val lcpx = render(linCapSnap, 100, 16).toPixelMap()
        assertEquals(0xFFEF4444.toInt(), lcpx[20, 8].toArgb())
        assertEquals(51, lcpx[80, 8].toArgb() ushr 24)

        // Frame 2 (High #3): ancestor-only Typography delta updates clean node 4 + detach drops node 2.
        val f2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 80f, 80f)
            .node(4, 1, 90f, 0f, 80f, 80f)
        f2.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            .set(1, NveTables.Typography.COLOR, inheritedBlue)
            .dirtyOwners(f2.id(1))
        f2.table(NveGaugeTables.Gauge.KEY, NveGaugeTables.Gauge.WORDS)
            .set(4, NveGaugeTables.Gauge.VALUE, 70f)
            .set(4, NveGaugeTables.Gauge.MIN, 0f)
            .set(4, NveGaugeTables.Gauge.MAX, 100f)
            .set(4, NveGaugeTables.Gauge.STYLE, NveGaugeTables.Values.GaugeStyle.CIRCULAR_CAPACITY)
            .detachedOwners(f2.id(2))
        f2.primary(4, 1)
        f2.dirty = intArrayOf()

        NveSceneCapture.capture(f2.reader(), { null }, state, registry)
        assertNull(state[f2.id(2)]?.component)
        val updated4 = state[f2.id(4)]?.component as NveGaugeSnapshot
        assertEquals(inheritedBlue, updated4.inheritedColorRgba)
        assertEquals(0xFF3B82F6.toInt(), render(updated4, 80, 80).toPixelMap()[40, 6].toArgb())

        // Frame gap (fullSync): removing all gauges prunes state cleanly.
        val f3 = TestScene(frameId = 10L, epoch = 1)
        NveSceneCapture.capture(f3.reader(), { null }, state, registry)
        assertNull(state[f2.id(4)])
    }
}
