package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.ConcaveShape
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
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

    @Test
    fun roundedBoxWithoutOverflowKeepsCornerBadgeUnclippedWhileOverflowClipsIt() {
        fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r
        val s = TestScene()
            .node(2, 1, 0f, 0f, 240f, 120f)
            // Unclipped rounded avatar (radius=30 on 60x60) at (20, 30) with red corner badge child overhanging top-right.
            .node(3, 2, 20f, 30f, 60f, 60f)
            .node(4, 3, 66f, 24f, 20f, 20f)
            // Same rounded avatar with overflow: hidden at (130, 30) and identical overhanging red corner badge child.
            .node(5, 2, 130f, 30f, 60f, 60f)
            .node(6, 5, 176f, 24f, 20f, 20f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
            .set(vis, 3, NvTables.Visual.BORDER_RADIUS, 30f)
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
            .set(vis, 5, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
            .set(vis, 5, NvTables.Visual.BORDER_RADIUS, 30f)
            .set(vis, 5, NvTables.Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN)
            .set(vis, 5, NvTables.Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            .set(vis, 6, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
        for (i in 2..6) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(240.dp, 120.dp).testTag("surface"))
        }
        compose.waitForIdle()

        val density = hostView!!.resources.displayMetrics.density
        val bmp = android.graphics.Bitmap.createBitmap((240 * density).toInt(), (120 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
        compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val red = Triple(220, 38, 38); val blue = Triple(59, 130, 246); val bg = Triple(240, 240, 240)
        // Badge pixel outside the unclipped circle (top-right corner at 82, 28) MUST be visible red!
        assertEquals("unclipped rounded box preserves overflowing corner badge", red, px(82, 28))
        // Identical badge pixel on the overflow: hidden rounded box MUST be clipped to background!
        assertEquals("overflow: hidden rounded box clips overflowing corner badge", bg, px(192, 28))
        // Interior pixel starts at exact avatar blue.
        assertEquals("unpressed interior pixel is avatar blue", blue, px(50, 60))

        // Press on unclipped rounded box: interior pixel MUST darken while rounded corner stays bg and badge stays red.
        compose.onNodeWithTag("surface").performTouchInput { down(Offset(50f * density, 60f * density)) }
        compose.waitForIdle()
        fun snapPx(x: Int, y: Int): Triple<Int, Int, Int> {
            val snap = android.graphics.Bitmap.createBitmap((240 * density).toInt(), (120 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(snap)) }
            val c = snap.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val pressedInterior = snapPx(50, 60)
        assertTrue(
            "press indication must visibly darken interior pixel (was $blue, got $pressedInterior)",
            pressedInterior.third < blue.third - 20,
        )
        assertEquals("press indication must stay clipped inside rounded corner", bg, snapPx(22, 88))
        assertEquals("overflowing corner badge remains unclipped during press", red, snapPx(82, 28))

        // Release returns interior pixel to exact avatar blue and fires press event.
        compose.onNodeWithTag("surface").performTouchInput { up() }
        compose.waitForIdle()
        assertEquals("released interior pixel restores avatar blue", blue, snapPx(50, 60))
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) && it.node(0) == s.id(3) })
    }

    @Test
    fun squircleAndBorderShapeBoxesKeepOverflowingBadgesUnclippedUnlessOverflowClips() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r
        val s = TestScene()
            .node(2, 1, 0f, 0f, 240f, 120f)
            // Squircle (continuous corners, radius=24) with overflow visible + overhanging badge.
            .node(3, 2, 20f, 30f, 60f, 60f)
            .node(4, 3, 66f, 24f, 20f, 20f)
            // Custom BoxShape border_shape with overflow visible + overhanging badge.
            .node(5, 2, 130f, 30f, 60f, 60f)
            .node(6, 5, 176f, 24f, 20f, 20f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
            .set(vis, 3, NvTables.Visual.BORDER_RADIUS, 24f)
            .set(vis, 3, NvTables.Visual.CORNER_CURVE, NvTables.Values.CornerCurve.CONTINUOUS)
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
            .set(vis, 5, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
            .set(vis, 5, NvTables.Visual.BORDER_SHAPE, 301)
            .set(vis, 6, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
        for (i in 2..6) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.setEvents(inter, 5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)

        val host = FakeRuntimeHost(s)
        host.resources[301] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(ConcaveShape.BYTES))
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(240.dp, 120.dp).testTag("surface"))
        }
        compose.waitForIdle()

        val density = hostView!!.resources.displayMetrics.density
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val bmp = android.graphics.Bitmap.createBitmap((240 * density).toInt(), (120 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val red = Triple(220, 38, 38); val blue = Triple(59, 130, 246); val bg = Triple(240, 240, 240)
        assertEquals("unclipped squircle preserves overhanging badge", red, px(82, 28))
        assertEquals("unclipped border_shape preserves overhanging badge", red, px(192, 28))

        // Press inside the concave border_shape box: interior darkens, top-left concave notch (130..160 x 30..60) stays bg, badge stays red.
        compose.onNodeWithTag("surface").performTouchInput { down(Offset(145f * density, 65f * density)) }
        compose.waitForIdle()
        assertTrue("border_shape press darkens interior", px(145, 65).third < blue.third - 20)
        assertEquals("border_shape press stays clipped out of concave notch", bg, px(140, 40))
        assertEquals("border_shape overhanging badge remains unclipped during press", red, px(192, 28))
        compose.onNodeWithTag("surface").performTouchInput { up() }
        compose.waitForIdle()
        assertTrue(host.rings.any { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) && it.node(0) == s.id(5) })
    }

    @Test
    fun midPressRadiusChangeDoesNotUnderflowClippedIndicationPressCount() {
        fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r
        fun buildScene(frameId: Long, radius: Float): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 120f, 120f)
                .node(3, 2, 20f, 20f, 80f, 80f)
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
                .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
                .set(vis, 3, NvTables.Visual.BORDER_RADIUS, radius)
                .set(vis, 2, NvTables.Visual.OPACITY, 1f)
                .set(vis, 3, NvTables.Visual.OPACITY, 1f)
            s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            return s
        }

        val host = FakeRuntimeHost(buildScene(1L, 16f))
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(120.dp, 120.dp).testTag("surface"))
        }
        compose.waitForIdle()
        val density = hostView!!.resources.displayMetrics.density
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val bmp = android.graphics.Bitmap.createBitmap((120 * density).toInt(), (120 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val blue = Triple(59, 130, 246)

        // Start press on radius=16, recreate NvClippedIndication mid-press by changing radius -> 28,
        // then release (sends Release to fresh node with pressCount=0; must clamp at 0, never -1).
        compose.onNodeWithTag("surface").performTouchInput { down(Offset(60f * density, 60f * density)) }
        compose.waitForIdle()
        host.scene = buildScene(2L, 28f).apply { dirty = intArrayOf(3) }
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        compose.onNodeWithTag("surface").performTouchInput { up() }
        compose.waitForIdle()
        assertEquals("released interior restores blue", blue, px(60, 60))

        // Subsequent press MUST immediately darken interior (proves pressCount did not underflow to -1).
        compose.onNodeWithTag("surface").performTouchInput { down(Offset(60f * density, 60f * density)) }
        compose.waitForIdle()
        assertTrue("subsequent press after mid-press outline change must darken interior", px(60, 60).third < blue.third - 20)
        compose.onNodeWithTag("surface").performTouchInput { up() }
        compose.waitForIdle()
    }

    /** The style of a box may say how its focus looks. A tint of the host on top would be a second mark. */
    @Test
    fun aStyleForTheFocusIsTheOnlyMarkOfIt() {
        fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r
        val s = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 120f, 120f).node(3, 2, 0f, 0f, 60f, 60f).node(4, 2, 60f, 60f, 60f, 60f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(vis, 2, NvTables.Visual.OPACITY, 1f)
        for (i in 3..4) {
            s.set(vis, i, NvTables.Visual.OPACITY, 1f)
                .set(vis, i, NvTables.Visual.BACKGROUND, abgr(59, 130, 246))
                .set(vis, i, NvTables.Visual.BORDER_RADIUS, 16f)
            s.setEvents(inter, i, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        }
        s.focusable(3, NvRuntimeAbi.FOCUSABLE_OWN_MARK).focusable(4, NvRuntimeAbi.FOCUSABLE_HOST_MARK)
        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        var inputMode: InputModeManager? = null
        compose.setContent {
            hostView = LocalView.current
            inputMode = LocalInputModeManager.current
            NvSurface(controller, Modifier.size(120.dp, 120.dp).testTag("surface"))
        }
        compose.waitForIdle()
        compose.runOnUiThread { inputMode!!.requestInputMode(InputMode.Keyboard) }
        val density = hostView!!.resources.displayMetrics.density
        /** The colors in the middle of both boxes when box [index] has the focus. */
        fun colors(index: Int?): List<Int> {
            if (index != null) compose.onAllNodes(hasClickAction())[index].requestFocus().assertIsFocused()
            compose.waitForIdle()
            val size = (120 * density).toInt()
            val bmp = android.graphics.Bitmap.createBitmap(size, size, android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
            return listOf(bmp.getPixel(size / 4, size / 4), bmp.getPixel(size * 3 / 4, size * 3 / 4))
        }
        val plain = colors(null)
        assertEquals("no tint next to the mark of the style", plain, colors(0))
        val focused = colors(1)
        assertEquals(plain[0], focused[0])
        assertNotEquals("without a style, the host shows where the focus is", plain[1], focused[1])

        // The style changes while the box has the focus.
        for ((mark, tinted) in listOf(NvRuntimeAbi.FOCUSABLE_OWN_MARK to false, NvRuntimeAbi.FOCUSABLE_HOST_MARK to true)) {
            s.focusable(4, mark)
            compose.runOnIdle { controller.render() }
            assertEquals("mark $mark", if (tinted) focused[1] else plain[1], colors(null)[1])
        }
    }

    private fun stripeResource(side: Int, widthDp: Float, rgba: Int): NvResource {
        val wh = Math.round(widthDp * 100f).coerceIn(1, 65535)
        val meta = (side shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SIDE_SHIFT) or
            (NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_NONE shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_SHIFT) or
            (wh shl NvRuntimeAbi.BOX_BORDERS_STRIPE_WIDTH_SHIFT)
        return NvResource(io.github.nativeview.host.BoxBorders.KIND, recordOf(0, rgba, meta))
    }

    @Test
    fun flatClipDefaultFollowCurveOptOutAndSpinnerArcRenderInCompose() {
        val red = 0xFF0000FF.toInt() // ABGR
        val blue = 0xFFFF0000.toInt()
        val gray = 0xFF808080.toInt()
        val white = 0xFFFFFFFF.toInt()
        val leftOnly = NvResource(
            io.github.nativeview.host.BoxBorders.KIND,
            sideBorders(
                listOf(0f, 0f, 0f, 8f),
                listOf(0, 0, 0, red),
                listOf(NvTables.Values.BorderStyle.NONE, NvTables.Values.BorderStyle.NONE, NvTables.Values.BorderStyle.NONE, NvTables.Values.BorderStyle.SOLID),
            ),
        )
        val spinnerRes = NvResource(
            io.github.nativeview.host.BoxBorders.KIND,
            sideBorders(
                listOf(4f, 4f, 4f, 4f),
                listOf(blue, gray, gray, gray),
                List(4) { NvTables.Values.BorderStyle.SOLID },
            ),
        )
        fun buildScene(frameId: Long, join: Int): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 180f, 80f)
                .node(3, 2, 0f, 0f, 100f, 60f)
                .node(4, 2, 110f, 10f, 60f, 60f)
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(vis, 2, NvTables.Visual.BACKGROUND, white).set(vis, 2, NvTables.Visual.OPACITY, 1f)
                .set(vis, 3, NvTables.Visual.BACKGROUND, white).set(vis, 3, NvTables.Visual.OPACITY, 1f)
                .set(vis, 3, NvTables.Visual.BORDER_RADIUS, 16f)
                .set(vis, 3, NvTables.Visual.BOX_BORDERS, 401)
                .set(vis, 3, NvTables.Visual.BORDER_CORNER_JOIN, join)
                .set(vis, 4, NvTables.Visual.BACKGROUND, white).set(vis, 4, NvTables.Visual.OPACITY, 1f)
                .set(vis, 4, NvTables.Visual.BORDER_RADIUS, 30f)
                .set(vis, 4, NvTables.Visual.BOX_BORDERS, 402)
            return s
        }
        val host = FakeRuntimeHost(buildScene(1L, NvTables.Values.BorderCornerJoin.FLAT_CLIP))
        host.resources[401] = leftOnly
        host.resources[402] = spinnerRes
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(180.dp, 80.dp))
        }
        compose.waitForIdle()
        val d = hostView!!.resources.displayMetrics.density
        fun snap(): android.graphics.Bitmap =
            android.graphics.Bitmap.createBitmap((180 * d).toInt(), (80 * d).toInt(), android.graphics.Bitmap.Config.ARGB_8888).also {
                compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(it)) }
            }
        fun px(bmp: android.graphics.Bitmap, x: Float, y: Float): Int = bmp.getPixel((x * d).toInt(), (y * d).toInt())

        val b1 = snap()
        assertEquals(NvTables.Values.BorderCornerJoin.FLAT_CLIP, controller.scene[host.scene.id(3)]!!.box.borderCornerJoin)
        assertTrue("FlatClip left edge red", android.graphics.Color.red(px(b1, 4f, 30f)) > 200 && android.graphics.Color.blue(px(b1, 4f, 30f)) < 40)
        assertTrue("FlatClip has zero TL corner horn", android.graphics.Color.green(px(b1, 10f, 2f)) > 240)
        assertTrue("FlatClip has zero BL corner horn", android.graphics.Color.green(px(b1, 10f, 57f)) > 240)
        // SpinnerRecipe at (110, 10) 60x60 r=30: smooth curved top blue arc, no flat chord.
        assertTrue("spinner 12 o'clock blue", android.graphics.Color.blue(px(b1, 140f, 12f)) > 200 && android.graphics.Color.red(px(b1, 140f, 12f)) < 40)
        assertTrue("spinner curved top-left arc blue", android.graphics.Color.blue(px(b1, 126f, 15f)) > 200 && android.graphics.Color.red(px(b1, 126f, 15f)) < 40)
        assertTrue("spinner curved top-right arc blue", android.graphics.Color.blue(px(b1, 154f, 15f)) > 200 && android.graphics.Color.red(px(b1, 154f, 15f)) < 40)
        assertTrue("spinner interior stays white (no flat chord)", android.graphics.Color.red(px(b1, 140f, 17f)) > 240)
        assertTrue("spinner 6 o'clock track gray", android.graphics.Color.red(px(b1, 140f, 67f)) in 110..150)

        // Dynamically switch to FollowCurve -> Compose redraws curved corner arc pixels.
        host.scene = buildScene(2L, NvTables.Values.BorderCornerJoin.FOLLOW_CURVE).apply { dirty = intArrayOf(3) }
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(NvTables.Values.BorderCornerJoin.FOLLOW_CURVE, controller.scene[host.scene.id(3)]!!.box.borderCornerJoin)
        val b2 = snap()
        assertTrue("FollowCurve paints TL corner arc", android.graphics.Color.red(px(b2, 10f, 2f)) > 200 && android.graphics.Color.green(px(b2, 10f, 2f)) < 50)
        assertTrue("FollowCurve paints BL corner arc", android.graphics.Color.red(px(b2, 10f, 57f)) > 200 && android.graphics.Color.green(px(b2, 10f, 57f)) < 50)
    }

    @Test
    fun edgeStripeLtrRtlBorderlessAndDynamicClearRenderInCompose() {
        val blue = 0xFFFF0000.toInt() // ABGR
        val gray = 0xFF808080.toInt()
        val white = 0xFFFFFFFF.toInt()
        val stripeStart = stripeResource(NvRuntimeAbi.EDGE_STRIPE_SIDE_START, 4f, blue)
        fun buildScene(frameId: Long, stripeRes: Int): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 220f, 140f)
                .node(3, 2, 0f, 0f, 100f, 60f) // LTR 1px border + 4px Start stripe
                .node(4, 2, 110f, 0f, 100f, 60f) // RTL 1px border + 4px Start stripe
                .node(5, 2, 0f, 70f, 100f, 60f) // Borderless Start stripe
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            s.set(vis, 2, NvTables.Visual.BACKGROUND, white).set(vis, 2, NvTables.Visual.OPACITY, 1f)
            for (idx in listOf(3, 4)) {
                s.set(vis, idx, NvTables.Visual.BACKGROUND, white).set(vis, idx, NvTables.Visual.OPACITY, 1f)
                    .set(vis, idx, NvTables.Visual.BORDER_RADIUS, 12f)
                    .set(vis, idx, NvTables.Visual.BORDER_WIDTH, 1f)
                    .set(vis, idx, NvTables.Visual.BORDER_COLOR, gray)
                    .set(vis, idx, NvTables.Visual.BOX_BORDERS, stripeRes)
            }
            s.set(vis, 5, NvTables.Visual.BACKGROUND, white).set(vis, 5, NvTables.Visual.OPACITY, 1f)
                .set(vis, 5, NvTables.Visual.BORDER_RADIUS, 12f)
                .set(vis, 5, NvTables.Visual.BOX_BORDERS, stripeRes)
            s.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
            return s
        }
        val host = FakeRuntimeHost(buildScene(1L, 501))
        host.resources[501] = stripeStart
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(220.dp, 140.dp))
        }
        compose.waitForIdle()
        val d = hostView!!.resources.displayMetrics.density
        fun snap(): android.graphics.Bitmap =
            android.graphics.Bitmap.createBitmap((220 * d).toInt(), (140 * d).toInt(), android.graphics.Bitmap.Config.ARGB_8888).also {
                compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(it)) }
            }
        fun px(bmp: android.graphics.Bitmap, x: Float, y: Float): Int = bmp.getPixel((x * d).toInt(), (y * d).toInt())
        fun isBlue(c: Int) = android.graphics.Color.blue(c) > 200 && android.graphics.Color.red(c) < 40
        fun isGray(c: Int) = android.graphics.Color.red(c) in 110..150 && android.graphics.Color.blue(c) in 110..150
        fun isWhite(c: Int) = android.graphics.Color.red(c) > 240 && android.graphics.Color.green(c) > 240 && android.graphics.Color.blue(c) > 240

        val b1 = snap()
        assertTrue("LTR preserves 1px outer left border", isGray(px(b1, 0f, 30f)))
        assertTrue("LTR paints 4px padding-box blue stripe", isBlue(px(b1, 2.5f, 30f)))
        assertTrue("LTR card interior past stripe stays white", isWhite(px(b1, 7f, 30f)))
        assertFalse("LTR corner outside inner curve has zero blue bleed", isBlue(px(b1, 2.5f, 2.5f)))
        assertTrue("RTL preserves 1px outer right border", isGray(px(b1, 209f, 30f)))
        assertTrue("RTL Start stripe paints on right side", isBlue(px(b1, 207f, 30f)))
        assertTrue("RTL left interior stays white", isWhite(px(b1, 113f, 30f)))
        assertTrue("borderless stripe flushes to outer left edge", isBlue(px(b1, 1.5f, 100f)))
        assertTrue("borderless interior past stripe stays white", isWhite(px(b1, 6f, 100f)))

        // Dynamic stripe-none clears stripes across all 3 boxes and triggers Compose redraw.
        host.scene = buildScene(2L, 0).apply { dirty = intArrayOf(3, 4, 5) }
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        val b2 = snap()
        assertTrue("LTR stripe cleared", isWhite(px(b2, 2.5f, 30f)))
        assertTrue("RTL stripe cleared", isWhite(px(b2, 207f, 30f)))
        assertTrue("borderless stripe cleared", isWhite(px(b2, 1.5f, 100f)))
    }
}
