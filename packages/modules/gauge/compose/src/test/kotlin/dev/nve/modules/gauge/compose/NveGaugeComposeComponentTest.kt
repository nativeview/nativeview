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
class NveGaugeComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Test
    fun capturesAndRendersCircularAndLinearGaugesWithInheritedColorFallback() {
        val comp = NveGaugeComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val inheritedGreen = packRgba(16, 185, 129, 255)
        val tintRed = packRgba(239, 68, 68, 255)

        val scene = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 80f, 80f)
            .node(3, 1, 0f, 90f, 100f, 16f)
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
        scene.primary(2, 1).primary(3, 1)

        NveSceneCapture.capture(scene.reader(), { null }, state, registry)
        val circSnap = state[scene.id(2)]?.component as? NveGaugeSnapshot
        val linSnap = state[scene.id(3)]?.component as? NveGaugeSnapshot
        assertNotNull(circSnap)
        assertNotNull(linSnap)
        assertTrue(circSnap!!.circular)
        assertEquals(0.5f, circSnap.fraction, 1e-5f)
        assertEquals(inheritedGreen, circSnap.inheritedColorRgba)

        val painter = comp.createPainter()
        val circImg = ImageBitmap(80, 80)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(circImg), Size(80f, 80f)) {
            painter.draw(this, circSnap)
        }
        val cpx = circImg.toPixelMap()
        assertEquals(0xFF10B981.toInt(), cpx[40, 6].toArgb())

        val linImg = ImageBitmap(100, 16)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(linImg), Size(100f, 16f)) {
            painter.draw(this, linSnap!!)
        }
        val lpx = linImg.toPixelMap()
        assertEquals(0xFFEF4444.toInt(), lpx[20, 8].toArgb())
        assertEquals(51, lpx[85, 8].toArgb() ushr 24)
    }
}
