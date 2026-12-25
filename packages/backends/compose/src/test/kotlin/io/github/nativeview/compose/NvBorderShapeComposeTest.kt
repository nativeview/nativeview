package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.ConcaveShape
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvTables
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer

/** Robolectric Compose suite for `Visual::border_shape` capture, path building, shadows, and rendering. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvBorderShapeComposeTest {
    @get:Rule
    val compose = createComposeRule()

    @After
    fun clearBackend() {
        BoxShapeNative.setTestBackend(null)
    }

    @Test
    fun capturesBorderShapeAndBoxShadowsAndRendersInNvSurface() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        val shadows = NvBoxShadowsView.encode(
            NvBoxShadowsView.BoxShadow(0f, 6f, 8f, 0f, 0x00000080, false),
            NvBoxShadowsView.BoxShadow(0f, 1f, 3f, 0f, 0x00000040, true),
        )
        val grad = BackgroundFill.linear(90f, floatArrayOf(0f, 1f), intArrayOf(0xFF0000FF.toInt(), 0x0000FFFF))
        val s = TestScene()
            .node(2, 1, 16f, 16f, 140f, 90f)
            .node(3, 2, 0f, 0f, 140f, 90f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.BORDER_SHAPE, 201)
            .set(vis, 2, NvTables.Visual.BACKGROUND_FILL, 202)
            .set(vis, 2, NvTables.Visual.BOX_SHADOWS, 203)
            .set(vis, 2, NvTables.Visual.BORDER_COLOR, 0x00FF00FF)
            .set(vis, 2, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(vis, 2, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OUTLINE_COLOR, 0x0000FFFF)
            .set(vis, 2, NvTables.Visual.OUTLINE_WIDTH, 2f)
            .set(vis, 2, NvTables.Visual.OUTLINE_OFFSET, 3f)
            .set(vis, 3, NvTables.Visual.BACKGROUND, 0xFFFF00FF.toInt())

        val host = FakeRuntimeHost(s)
        host.resources[201] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(ConcaveShape.BYTES))
        host.resources[202] = NvResource(BackgroundFill.KIND, ByteBuffer.wrap(grad.encode()))
        host.resources[203] = NvResource(NvBoxShadowsView.KIND, ByteBuffer.wrap(shadows))

        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 140.dp)) }
        compose.waitForIdle()

        val node = controller.scene[s.id(2)]
        assertNotNull(node)
        assertNotNull(node!!.box.borderShape)
        assertArrayEquals(ConcaveShape.BYTES, node.box.borderShape!!.bytes)
        assertEquals(201, node.box.borderShapeResId)
        assertNotNull(node.box.boxShadows)
        assertEquals(2, node.box.boxShadows!!.shadowCount)

        // The clip shape resolves the same outline, scaled by density.
        val clip = NvContourShape(node.box.outline(2f)).createOutline(Size(280f, 180f), LayoutDirection.Ltr, Density(2f))
        val bounds = (clip as Outline.Generic).path.getBounds()
        assertEquals(280f, bounds.width, 0.5f)
        assertEquals(180f, bounds.height, 0.5f)

        // BoxShape::None (tag = 0) captures as null (inactive).
        val sNone = TestScene().node(2, 1, 0f, 0f, 100f, 60f)
        val visNone = sNone.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        sNone.set(visNone, 2, NvTables.Visual.BORDER_SHAPE, 204)
        val hostNone = FakeRuntimeHost(sNone)
        hostNone.resources[204] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(byteArrayOf(0, 0, 0, 0)))
        val ctrlNone = NvSurfaceController(hostNone)
        ctrlNone.start(NvSource.App("/libnv_app.so"))
        assertNull("BoxShape::None must capture as null", ctrlNone.scene[sNone.id(2)]!!.box.borderShape)

        // Concave cutout hit-test via BoxShapeNative.containsPointScaled.
        assertFalse(BoxShapeNative.containsPointScaled(ConcaveShape.BYTES, 20f, 20f, 280f, 180f, 2f))
        assertTrue(BoxShapeNative.containsPointScaled(ConcaveShape.BYTES, 140f, 100f, 280f, 180f, 2f))
    }

    @Test
    fun collapsedBorderShapeHidesClippedChildren() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        val s = TestScene()
            .node(2, 1, 0f, 0f, 100f, 60f)
            .node(3, 2, 0f, 0f, 100f, 60f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.BORDER_SHAPE, 201)
            .set(vis, 2, NvTables.Visual.BORDER_COLOR, 0x4000FF00) // packed ABGR translucent green: an unclipped child would show
            .set(vis, 2, NvTables.Visual.BORDER_WIDTH, 30f) // >= min(w, h) / 2: no padding box
            .set(vis, 2, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.CLIP)
            .set(vis, 2, NvTables.Visual.OPACITY, 1f)
            .set(vis, 3, NvTables.Visual.BACKGROUND, 0xFF00FFFF.toInt()) // packed ABGR: yellow
            .set(vis, 3, NvTables.Visual.OPACITY, 1f)
        val host = FakeRuntimeHost(s)
        host.resources[201] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(ConcaveShape.BYTES))
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(120.dp, 80.dp))
        }
        compose.waitForIdle()

        // `captureToImage` times out under Robolectric (robolectric#8071); draw the view instead.
        val bmp = android.graphics.Bitmap.createBitmap(120, 80, android.graphics.Bitmap.Config.ARGB_8888)
        compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
        var yellow = 0
        var green = 0
        for (x in 0 until 100) for (y in 0 until 60) {
            val c = bmp.getPixel(x, y)
            val r = android.graphics.Color.red(c); val g = android.graphics.Color.green(c); val b = android.graphics.Color.blue(c)
            if (r > 150 && g > 150 && b < 80) yellow++
            if (g > r + 20 && g > b + 20) green++
        }
        assertTrue("the translucent border itself paints", green > 0)
        assertEquals("collapsed inner path draws no clipped child", 0, yellow)
    }

    /** Like on Views and the web, the border of a clipping button is part of the button. */
    @Test
    fun pressesCountOnTheBordersOfAClippingBox() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 60f, 60f)
            .node(3, 1, 80f, 0f, 60f, 60f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        for ((index, width) in listOf(2 to 12f, 3 to 30f)) { // The second one is all border.
            s.set(vis, index, NvTables.Visual.OPACITY, 1f)
                .set(vis, index, NvTables.Visual.BORDER_WIDTH, width)
                .set(vis, index, NvTables.Visual.BORDER_COLOR, 0xFF0000FF.toInt())
                .set(vis, index, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
                .set(vis, index, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            s.setEvents(inter, index, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        }
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 140.dp).testTag("surface")) }
        fun pressedAt(x: Float, y: Float): Int? {
            host.rings.clear()
            compose.onNodeWithTag("surface").performTouchInput { click(Offset(x * density, y * density)) }
            compose.waitForIdle()
            return host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0)
        }
        assertEquals("inside", s.id(2), pressedAt(30f, 30f))
        assertEquals("on the border", s.id(2), pressedAt(4f, 30f))
        assertEquals("on borders that meet", s.id(3), pressedAt(110f, 30f))
        assertNull("beside the box", pressedAt(70f, 30f))
    }
}
