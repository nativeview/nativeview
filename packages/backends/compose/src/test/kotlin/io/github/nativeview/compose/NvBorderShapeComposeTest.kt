package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxShapeNative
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

    private val shapeBytes = byteArrayOf(3, 0, 0, 0)

    private val concaveBackend = object : BoxShapeNative.Backend {
        override fun resolveBoxShape(
            shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
            outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
        ): Int {
            val l = x + insetPx; val t = y + insetPx
            val r = x + w - insetPx; val b = y + h - insetPx
            val cutX = x + 30f + insetPx; val cutY = y + 30f + insetPx
            if (r <= l || b <= t) return BoxShapeNative.STATUS_INVALID
            outCounts[0] = 7; outCounts[1] = 12
            if (outVerbs == null || outVerbs.size < 7 || outCoords == null || outCoords.size < 12) {
                return BoxShapeNative.STATUS_TRUNCATED
            }
            val pts = floatArrayOf(cutX, t, r, t, r, b, l, b, l, cutY, cutX, cutY)
            outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
            for (i in 1..5) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
            outVerbs[6] = BoxShapeNative.VERB_CLOSE
            System.arraycopy(pts, 0, outCoords, 0, 12)
            return BoxShapeNative.STATUS_OK
        }

        override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float): Boolean =
            px in 0f..w && py in 0f..h && !(px < 30f && py < 30f)
    }

    @After
    fun clearBackend() {
        BoxShapeNative.setTestBackend(null)
    }

    @Test
    fun capturesBorderShapeAndBoxShadowsAndRendersInNvSurface() {
        BoxShapeNative.setTestBackend(concaveBackend)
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
        host.resources[201] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(shapeBytes))
        host.resources[202] = NvResource(BackgroundFill.KIND, ByteBuffer.wrap(grad.encode()))
        host.resources[203] = NvResource(NvBoxShadowsView.KIND, ByteBuffer.wrap(shadows))

        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        compose.setContent { NvSurface(controller, Modifier.size(200.dp, 140.dp)) }
        compose.waitForIdle()

        val node = controller.scene[s.id(2)]
        assertNotNull(node)
        assertNotNull(node!!.box.borderShape)
        assertArrayEquals(shapeBytes, node.box.borderShape!!.bytes)
        assertEquals(201, node.box.borderShapeResId)
        assertNotNull(node.box.boxShadows)
        assertEquals(2, node.box.boxShadows!!.shadowCount)

        // Path helper builds a valid non-empty Compose Path scaled by density.
        val path = Path()
        assertTrue(nvBuildBoxShapePath(path, shapeBytes, 0f, 0f, 280f, 180f, 0f, 2f))
        val bounds = path.getBounds()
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
        assertFalse(BoxShapeNative.containsPointScaled(shapeBytes, 20f, 20f, 280f, 180f, 2f))
        assertTrue(BoxShapeNative.containsPointScaled(shapeBytes, 140f, 100f, 280f, 180f, 2f))
    }

    @Test
    fun collapsedBorderShapeHidesClippedChildren() {
        BoxShapeNative.setTestBackend(concaveBackend)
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
        host.resources[201] = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(shapeBytes))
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
}
