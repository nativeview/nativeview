package dev.nve.modules.toggle.compose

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
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables
import dev.nve.modules.toggle.generated.NveToggleTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
class NveToggleComposeComponentTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun render(comp: NveToggleComposeComponent, snap: NveToggleSnapshot, w: Int = 60, h: Int = 32): ImageBitmap {
        val image = ImageBitmap(w, h)
        val painter = comp.createPainter()
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(image), Size(w.toFloat(), h.toFloat())) {
            painter.draw(this, snap)
        }
        return image
    }

    @Test
    fun capturesToggleAndDrawsPixelsWithVisualChildDeferral() {
        val comp = NveToggleComposeComponent()
        val registry = NveComposeComponentRegistry().register(comp)
        val state = NveSceneState()
        val tint = packRgba(34, 197, 94, 255)

        val s1 = TestScene(frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
            .boxKind(3, NveRuntimeAbi.BOX_KIND_NONE)
        val t1 = s1.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS)
        t1.set(2, NveToggleTables.Toggle.CHECKED, true)
        t1.set(2, NveToggleTables.Toggle.TINT, tint)
        s1.primary(2, 0)

        NveSceneCapture.capture(s1.reader(), { null }, state, registry)
        val snap1 = state[s1.id(2)]?.component as? NveToggleSnapshot
        assertNotNull(snap1)
        assertTrue(snap1!!.checked)
        assertFalse(snap1.hasVisualChildren)

        val px1 = render(comp, snap1).toPixelMap()
        assertEquals(0xFF22C55E.toInt(), px1[12, 16].toArgb())
        assertEquals(0xFFFFFFFF.toInt(), px1[44, 16].toArgb())

        // Visible child -> defers painting.
        val s2 = TestScene(frameId = 2L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
        val t2 = s2.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS)
        t2.set(2, NveToggleTables.Toggle.CHECKED, true)
        s2.primary(2, 0)
        s2.dirty = intArrayOf(2, 3)

        NveSceneCapture.capture(s2.reader(), { null }, state, registry)
        val snap2 = state[s2.id(2)]?.component as? NveToggleSnapshot
        assertNotNull(snap2)
        assertTrue(snap2!!.hasVisualChildren)

        val px2 = render(comp, snap2).toPixelMap()
        assertEquals(0, px2[12, 16].toArgb())
        assertEquals(0, px2[44, 16].toArgb())

        // Hidden input child is ignored -> still paints.
        val s3 = TestScene(frameId = 3L, epoch = 1)
            .node(2, 1, 0f, 0f, 60f, 32f)
            .node(3, 2, 0f, 0f, 10f, 10f)
        val t3 = s3.table(NveToggleTables.Toggle.KEY, NveToggleTables.Toggle.WORDS)
        t3.set(2, NveToggleTables.Toggle.CHECKED, false)
        s3.primary(2, 0)
        s3.table(NveTables.TextInput.KEY, NveTables.TextInput.WORDS)
            .set(3, NveTables.TextInput.INPUT_KIND, NveTables.Values.InputKind.HIDDEN)
        s3.dirty = intArrayOf(2, 3)

        NveSceneCapture.capture(s3.reader(), { null }, state, registry)
        val snap3 = state[s3.id(2)]?.component as? NveToggleSnapshot
        assertNotNull(snap3)
        assertFalse(snap3!!.hasVisualChildren)
        val px3 = render(comp, snap3).toPixelMap()
        assertEquals(0xFFFFFFFF.toInt(), px3[16, 16].toArgb())
    }
}
