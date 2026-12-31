package io.github.nativeview.compose

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.FrameLayout
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.ConcaveShape
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables.Values.BlendMode
import io.github.nativeview.host.generated.NvTables.Values.BorderStyle
import io.github.nativeview.host.generated.NvTables.Values.CornerCurve
import io.github.nativeview.host.generated.NvTables.Values.Overflow
import io.github.nativeview.host.generated.NvTables.Visual
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import kotlin.math.abs

private const val WIDTH = 160
private const val HEIGHT = 120
private const val RED = 0xFF0000FF.toInt() // packed ABGR
private const val GREEN = 0xFF00FF00.toInt()
private const val BLUE = 0xFFFF0000.toInt()
private const val BLACK = 0xFF000000.toInt()
private const val WHITE = 0xFFFFFFFF.toInt()
private const val HALF_GREEN = 0x8000FF00.toInt()

/** Renders the same scenes with Android Views and with Compose: both paint the same pixels. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w411dp-h891dp-420dpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvViewsParityTest {
    @get:Rule
    val compose = createComposeRule()

    private val resources = HashMap<Int, NvResource>()

    /** Serves the scene's resources to the Views renderer. */
    private inner class ViewsHost : FrameHost {
        private var kind = Key64.ZERO
        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollTo(nodeId: Int, x: Float, y: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resourceKind(): Key64 = kind
        override fun resource(id: Int): ByteBuffer? {
            kind = resources[id]?.kind ?: Key64.ZERO
            return resources[id]?.bytes?.duplicate()
        }
    }

    @Before
    fun shapes() = BoxShapeNative.setTestBackend(ConcaveShape)

    @After
    fun noShapes() = BoxShapeNative.setTestBackend(null)

    private inner class Scene {
        val nodes = TestScene(capacity = 24).node(2, 1, 0f, 0f, WIDTH.toFloat(), HEIGHT.toFloat())
        private val visual = nodes.table(Visual.KEY, Visual.WORDS)
        private var nextResource = 100

        init {
            style(2, Visual.BACKGROUND to WHITE)
        }

        fun box(index: Int, parent: Int, x: Float, y: Float, w: Float, h: Float, vararg style: Pair<FieldSpec, Any>) {
            nodes.node(index, parent, x, y, w, h)
            style(index, *style)
        }

        private fun style(index: Int, vararg style: Pair<FieldSpec, Any>) {
            nodes.set(visual, index, Visual.OPACITY, 1f)
            for ((field, value) in style) {
                when (value) {
                    is Float -> nodes.set(visual, index, field, value)
                    is Int -> nodes.set(visual, index, field, value)
                    is NvResource -> nodes.set(visual, index, field, nextResource.also { resources[it] = value; nextResource++ })
                    else -> error("no word for $value")
                }
            }
        }
    }

    private class Pixels(private val bitmap: Bitmap, private val density: Float) {
        fun px(x: Int, y: Int): Int = bitmap.getPixel(x, y)

        /** The color at a dp position. */
        fun at(x: Float, y: Float): Int = px((x * density).toInt(), (y * density).toInt())
    }

    private fun paint(view: View, density: Float): Bitmap {
        val bitmap = Bitmap.createBitmap((WIDTH * density).toInt(), (HEIGHT * density).toInt(), Bitmap.Config.ARGB_8888)
        view.draw(Canvas(bitmap))
        return bitmap
    }

    /** Paints [scene] with both toolkits, compares every pixel, and hands one result to [check]. */
    private fun assertSamePixels(scene: Scene, check: (Pixels) -> Unit) {
        val host = FakeRuntimeHost(scene.nodes)
        host.resources.putAll(resources)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        lateinit var view: View
        compose.setContent {
            view = LocalView.current
            NvSurface(controller, Modifier.size(WIDTH.dp, HEIGHT.dp))
        }
        compose.waitForIdle()
        val density = view.resources.displayMetrics.density
        val inCompose = compose.runOnIdle { paint(view, density) }
        val inViews = compose.runOnIdle {
            val root = FrameLayout(view.context)
            NvSceneRenderer(view.context, root, density).apply(scene.nodes.reader(), ViewsHost())
            val w = (WIDTH * density).toInt()
            val h = (HEIGHT * density).toInt()
            root.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
            root.layout(0, 0, w, h)
            paint(root, density)
        }
        var different = 0
        var worst = ""
        var most = 0
        for (y in 0 until inViews.height) for (x in 0 until inViews.width) {
            val a = inViews.getPixel(x, y)
            val b = inCompose.getPixel(x, y)
            val d = maxOf(abs(Color.red(a) - Color.red(b)), abs(Color.green(a) - Color.green(b)), abs(Color.blue(a) - Color.blue(b)))
            if (d > 2) different++
            if (d > most) {
                most = d
                worst = "($x, $y): Views ${Integer.toHexString(a)}, Compose ${Integer.toHexString(b)}"
            }
        }
        assertEquals("pixels that differ, most at $worst", 0, different)
        check(Pixels(inViews, density))
    }

    private fun fill(value: BackgroundFill) = NvResource(BackgroundFill.KIND, ByteBuffer.wrap(value.encode()))
    private fun mask(bytes: ByteBuffer) = NvResource(NvMaskImageView.KIND, bytes)
    private fun borders(bytes: ByteBuffer) = NvResource(BoxBorders.KIND, bytes)
    private val concave = NvResource(BoxShapeNative.RESOURCE_KIND, ByteBuffer.wrap(ConcaveShape.BYTES))

    @Test
    fun uniformBordersInEveryStyleAndCorner() {
        val s = Scene()
        val each = listOf(BorderStyle.SOLID, BorderStyle.DASHED, BorderStyle.DOTTED, BorderStyle.DOUBLE)
        each.forEachIndexed { i, style ->
            val x = 8f + 40f * i
            s.box(3 + i, 2, x, 8f, 32f, 24f, Visual.BACKGROUND to RED, Visual.BORDER_COLOR to HALF_GREEN, Visual.BORDER_WIDTH to 4.4f, Visual.BORDER_STYLE to style)
            s.box(7 + i, 2, x, 48f, 32f, 24f, Visual.BORDER_COLOR to BLUE, Visual.BORDER_WIDTH to 1.2f, Visual.BORDER_STYLE to style, Visual.BORDER_RADIUS to 8f)
            s.box(
                11 + i, 2, x, 88f, 32f, 24f, Visual.BACKGROUND to GREEN, Visual.BORDER_COLOR to BLACK, Visual.BORDER_WIDTH to 3f,
                Visual.BORDER_STYLE to style, Visual.BORDER_RADIUS to 10f, Visual.CORNER_CURVE to CornerCurve.CONTINUOUS,
            )
        }
        assertSamePixels(s) { p ->
            // 4.4 dp at 2.625 is 11.55 px: 12 whole pixels, and the fill reaches under the border.
            val under = p.px(21 + 11, 60)
            assertTrue("the last border pixel shows the fill through: ${Integer.toHexString(under)}", Color.red(under) in 120..135 && Color.green(under) in 120..135)
            assertEquals(Color.RED, p.px(21 + 12, 60))
        }
    }

    @Test
    fun sidesDifferInWidthColorAndStyleAndFollowTheDirection() {
        val s = Scene()
        val sides = sideBorders(listOf(2f, 4f, 6f, 8f), listOf(RED, GREEN, BLUE, BLACK), List(4) { BorderStyle.SOLID }, logical = true)
        val mixed = sideBorders(listOf(6f, 6f, 6f, 6f), listOf(RED, GREEN, BLUE, BLACK), listOf(BorderStyle.DASHED, BorderStyle.DOUBLE, BorderStyle.DOTTED, BorderStyle.SOLID))
        s.box(3, 2, 8f, 8f, 64f, 40f, Visual.BOX_BORDERS to borders(sides))
        s.box(4, 2, 88f, 8f, 64f, 40f, Visual.BOX_BORDERS to borders(sides), Visual.BORDER_RADIUS to 12f)
        s.box(5, 2, 8f, 64f, 64f, 40f, Visual.BOX_BORDERS to borders(mixed), Visual.BACKGROUND to WHITE)
        s.box(6, 2, 88f, 64f, 64f, 40f, Visual.BOX_BORDERS to borders(mixed), Visual.BORDER_RADIUS to 12f)
        s.nodes.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
        assertSamePixels(s) { p ->
            assertEquals("left to right: the inline end is the right side", Color.BLACK, p.at(12f, 28f))
            assertEquals(Color.GREEN, p.at(70f, 28f))
            assertEquals("right to left: the sides swap", Color.GREEN, p.at(90f, 28f))
            assertEquals(Color.BLACK, p.at(148f, 28f))
        }
    }

    @Test
    fun fills() {
        val s = Scene()
        val offsets = floatArrayOf(0f, 1f)
        val colors = intArrayOf(RED, BLUE)
        val continuous = Visual.CORNER_CURVE to CornerCurve.CONTINUOUS
        s.box(3, 2, 8f, 8f, 40f, 40f, Visual.BACKGROUND_FILL to fill(BackgroundFill.linear(90f, offsets, colors)))
        s.box(4, 2, 56f, 8f, 40f, 40f, Visual.BACKGROUND_FILL to fill(BackgroundFill.radial(0.5f, 0.5f, 0.5f, offsets, colors)), Visual.BORDER_RADIUS to 12f)
        s.box(5, 2, 104f, 8f, 40f, 40f, Visual.BACKGROUND_FILL to fill(BackgroundFill.conic(0.5f, 0.5f, 1f, offsets, colors)), Visual.BORDER_RADIUS to 12f, continuous)
        s.box(6, 2, 8f, 64f, 40f, 40f, Visual.BACKGROUND_FILL to fill(BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 0.2f, 0.9f, 0.3f, 0.5f)))
        // A transparent fill replaces the background color.
        s.box(7, 2, 56f, 64f, 40f, 40f, Visual.BACKGROUND to RED, Visual.BACKGROUND_FILL to fill(BackgroundFill.wideSolid(BackgroundFill.ColorSpace.SRGB, 1f, 0f, 0f, 0f)))
        s.box(8, 2, 104f, 64f, 40f, 40f, Visual.BACKGROUND to BLUE, Visual.BORDER_RADIUS to 99f)
        assertSamePixels(s) { p ->
            assertTrue("90deg runs left to right", Color.red(p.at(10f, 28f)) > 230 && Color.blue(p.at(46f, 28f)) > 230)
            assertTrue(Color.green(p.at(28f, 84f)) in 200..255 && Color.red(p.at(28f, 84f)) in 90..160)
            assertEquals(Color.WHITE, p.at(76f, 84f))
            assertEquals("a pill", Color.WHITE, p.at(106f, 66f))
        }
    }

    @Test
    fun focusRingAndOutlineSurroundTheBox() {
        val s = Scene()
        fun ring(inset: Boolean) = borders(
            recordOf(
                NvRuntimeAbi.BOX_BORDERS_FLAG_RING_WIDTH or NvRuntimeAbi.BOX_BORDERS_FLAG_RING_COLOR or
                    NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_WIDTH or NvRuntimeAbi.BOX_BORDERS_FLAG_RING_OFFSET_COLOR or
                    if (inset) NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET_SET or NvRuntimeAbi.BOX_BORDERS_FLAG_RING_INSET else 0,
                2f, BLUE, 2f, GREEN,
            ),
        )
        val outline = arrayOf(Visual.OUTLINE_COLOR to RED, Visual.OUTLINE_WIDTH to 3f, Visual.OUTLINE_OFFSET to 6f)
        s.box(3, 2, 24f, 16f, 40f, 24f, Visual.BOX_BORDERS to ring(false), Visual.BORDER_RADIUS to 8f, *outline, Visual.OUTLINE_STYLE to BorderStyle.SOLID)
        s.box(4, 2, 96f, 16f, 40f, 24f, Visual.BOX_BORDERS to ring(true), *outline, Visual.OUTLINE_STYLE to BorderStyle.DASHED)
        s.box(5, 2, 24f, 72f, 40f, 24f, *outline, Visual.OUTLINE_STYLE to BorderStyle.DOUBLE, Visual.BORDER_RADIUS to 12f, Visual.CORNER_CURVE to CornerCurve.CONTINUOUS)
        s.box(6, 2, 96f, 64f, 40f, 40f, Visual.BORDER_SHAPE to concave, Visual.BACKGROUND to BLACK, *outline, Visual.OUTLINE_STYLE to BorderStyle.SOLID)
        assertSamePixels(s) { p ->
            assertEquals("ring offset", Color.GREEN, p.at(23f, 28f))
            assertEquals("ring", Color.BLUE, p.at(21f, 28f))
            assertEquals("outline outside both", Color.RED, p.at(16.5f, 28f))
            assertEquals("an inset ring starts inside", Color.GREEN, p.at(97f, 28f))
            assertEquals(Color.BLUE, p.at(99f, 28f))
        }
    }

    @Test
    fun childrenPaintAboveBordersAndEndAtThePaddingBox() {
        val s = Scene()
        val hidden = arrayOf(Visual.OVERFLOW_X to Overflow.HIDDEN, Visual.OVERFLOW_Y to Overflow.HIDDEN)
        val left = borders(sideBorders(listOf(0f, 0f, 0f, 8f), listOf(RED, RED, RED, RED), List(4) { BorderStyle.SOLID }))
        s.box(3, 2, 8f, 8f, 40f, 40f, Visual.BORDER_COLOR to RED, Visual.BORDER_WIDTH to 4f)
        s.box(4, 3, 8f, 8f, 16f, 16f, Visual.BACKGROUND to BLUE)
        s.box(5, 2, 56f, 8f, 40f, 40f, Visual.BORDER_COLOR to RED, Visual.BORDER_WIDTH to 4f, Visual.BORDER_RADIUS to 12f, *hidden)
        s.box(6, 5, 56f, 8f, 80f, 40f, Visual.BACKGROUND to BLUE)
        s.box(7, 2, 104f, 8f, 40f, 40f, Visual.BOX_BORDERS to left, *hidden)
        s.box(8, 7, 104f, 8f, 40f, 40f, Visual.BACKGROUND to BLUE)
        s.box(9, 2, 8f, 64f, 40f, 40f, Visual.BORDER_COLOR to HALF_GREEN, Visual.BORDER_WIDTH to 20f, *hidden)
        s.box(10, 9, 8f, 64f, 40f, 40f, Visual.BACKGROUND to RED)
        s.box(11, 2, 56f, 64f, 48f, 48f, Visual.BORDER_SHAPE to concave, Visual.BORDER_COLOR to BLACK, Visual.BORDER_WIDTH to 4f, *hidden)
        s.box(12, 11, 56f, 64f, 48f, 48f, Visual.BACKGROUND to GREEN)
        assertSamePixels(s) { p ->
            assertEquals("a child covers the border under it", Color.BLUE, p.at(10f, 10f))
            assertEquals("overflow ends at the border", Color.RED, p.at(58f, 28f))
            assertEquals("and at the box", Color.WHITE, p.at(98f, 28f))
            assertEquals("only the bordered side is inset", Color.RED, p.at(108f, 28f))
            assertEquals(Color.BLUE, p.at(142f, 10f))
            assertEquals("borders that meet leave no room for children", 0, (0 until 40).count { Color.red(p.at(8.5f + it, 84f)) > 200 && Color.green(p.at(8.5f + it, 84f)) < 100 })
        }
    }

    @Test
    fun zIndexOrdersSiblingsWithoutAShadow() {
        val s = Scene()
        s.box(3, 2, 8f, 8f, 64f, 64f, Visual.BACKGROUND to RED, Visual.Z_INDEX to 2)
        s.box(4, 2, 40f, 40f, 64f, 64f, Visual.BACKGROUND to BLUE)
        s.box(5, 2, 88f, 16f, 40f, 40f, Visual.BACKGROUND to GREEN, Visual.Z_INDEX to 1)
        assertSamePixels(s) { p ->
            assertEquals("the higher index covers a later sibling", Color.RED, p.at(60f, 60f))
            assertEquals(Color.GREEN, p.at(96f, 48f))
            assertEquals("no shadow", Color.WHITE, p.at(20f, 74f))
        }
    }

    @Test
    fun masksAndBlendModes() {
        val s = Scene()
        val stops = arrayOf<Number>(0f, WHITE, 1f, 0x00FFFFFF)
        val linear = recordOf(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 90f, 2, *stops)
        val luminance = recordOf(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR or (NvRuntimeAbi.MASK_MODE_LUMINANCE shl 8), 0f, 2, 0f, BLACK, 1f, WHITE)
        val conic = recordOf(NvRuntimeAbi.MASK_IMAGE_TAG_CONIC, 0.5f, 0.5f, 0f, 2, *stops)
        s.box(3, 2, 8f, 8f, 40f, 40f, Visual.BACKGROUND to RED, Visual.MASK_IMAGE to mask(linear))
        s.box(4, 2, 56f, 8f, 40f, 40f, Visual.BACKGROUND to RED, Visual.MASK_IMAGE to mask(radialMask(ry = 0.5f)))
        s.box(5, 2, 104f, 8f, 40f, 40f, Visual.BACKGROUND to RED, Visual.MASK_IMAGE to mask(luminance))
        s.box(6, 2, 8f, 64f, 40f, 40f, Visual.BACKGROUND to RED, Visual.BORDER_RADIUS to 12f, Visual.MASK_IMAGE to mask(conic))
        s.box(7, 2, 56f, 64f, 40f, 40f, Visual.BACKGROUND to RED)
        s.box(8, 2, 76f, 64f, 40f, 40f, Visual.BACKGROUND to GREEN, Visual.MIX_BLEND_MODE to BlendMode.DIFFERENCE)
        assertSamePixels(s) { p ->
            assertEquals("kept", 255, Color.red(p.at(9f, 28f)))
            assertTrue("masked to white", Color.green(p.at(46f, 28f)) > 230)
            assertTrue("the ellipse is flat", Color.green(p.at(76f, 12f)) > 200 && Color.green(p.at(60f, 28f)) > Color.green(p.at(70f, 28f)))
            assertTrue("dark luminance hides", Color.green(p.at(124f, 46f)) > 230 && Color.green(p.at(124f, 10f)) < 25)
        }
    }

    @Test
    fun shapedBoxesWithShadows() {
        val s = Scene()
        val shadows = NvResource(
            NvBoxShadowsView.KIND,
            ByteBuffer.wrap(
                NvBoxShadowsView.encode(
                    NvBoxShadowsView.BoxShadow(4f, 4f, 4f, 0f, BLACK, false),
                    NvBoxShadowsView.BoxShadow(0f, 0f, 4f, 2f, BLUE, true),
                ),
            ),
        )
        listOf(BorderStyle.SOLID, BorderStyle.DASHED, BorderStyle.DOUBLE).forEachIndexed { i, style ->
            s.box(
                3 + i, 2, 8f + 48f * i, 8f, 40f, 40f, Visual.BORDER_SHAPE to concave, Visual.BOX_SHADOWS to shadows, Visual.BACKGROUND to GREEN,
                Visual.BORDER_COLOR to RED, Visual.BORDER_WIDTH to 4f, Visual.BORDER_STYLE to style,
            )
        }
        val sides = sideBorders(listOf(2f, 4f, 6f, 8f), listOf(RED, GREEN, BLUE, BLACK), List(4) { BorderStyle.SOLID })
        s.box(6, 2, 8f, 64f, 40f, 40f, Visual.BORDER_SHAPE to concave, Visual.BOX_BORDERS to borders(sides), Visual.BACKGROUND to WHITE)
        assertSamePixels(s) { p ->
            assertEquals("the cut corner stays empty", Color.WHITE, p.at(12f, 12f))
            assertEquals(Color.RED, p.at(46f, 28f))
            assertTrue("the shadow falls outside", Color.red(p.at(49f, 40f)) < 200)
        }
    }

    @Test
    fun flatClipFollowCurveSpinnerAndEdgeStripeMatchBetweenViewsAndCompose() {
        val s = Scene()
        val leftRed = borders(
            sideBorders(listOf(0f, 0f, 0f, 6f), listOf(0, 0, 0, RED), listOf(BorderStyle.NONE, BorderStyle.NONE, BorderStyle.NONE, BorderStyle.SOLID)),
        )
        val spinner = borders(sideBorders(listOf(4f, 4f, 4f, 4f), listOf(BLUE, BLACK, BLACK, BLACK), List(4) { BorderStyle.SOLID }))
        val stripeMeta = (NvRuntimeAbi.EDGE_STRIPE_SIDE_START shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SIDE_SHIFT) or
            (NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_NONE shl NvRuntimeAbi.BOX_BORDERS_STRIPE_SEM_SHIFT) or
            (400 shl NvRuntimeAbi.BOX_BORDERS_STRIPE_WIDTH_SHIFT)
        val stripeStart = borders(recordOf(0, BLUE, stripeMeta))
        s.box(3, 2, 8f, 8f, 44f, 44f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 14f, Visual.BOX_BORDERS to leftRed)
        s.box(
            4, 2, 60f, 8f, 44f, 44f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 14f, Visual.BOX_BORDERS to leftRed,
            Visual.BORDER_CORNER_JOIN to io.github.nativeview.host.generated.NvTables.Values.BorderCornerJoin.FOLLOW_CURVE,
        )
        s.box(5, 2, 112f, 8f, 40f, 40f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 20f, Visual.BOX_BORDERS to spinner)
        s.box(6, 2, 8f, 64f, 44f, 44f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 10f, Visual.BORDER_WIDTH to 1f, Visual.BORDER_COLOR to BLACK, Visual.BOX_BORDERS to stripeStart)
        s.box(7, 2, 60f, 64f, 44f, 44f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 10f, Visual.BORDER_WIDTH to 1f, Visual.BORDER_COLOR to BLACK, Visual.BOX_BORDERS to stripeStart)
        s.box(8, 2, 112f, 64f, 40f, 44f, Visual.BACKGROUND to WHITE, Visual.BORDER_RADIUS to 10f, Visual.BOX_BORDERS to stripeStart)
        s.nodes.layoutDirection(7, NvRuntimeAbi.LAYOUT_DIR_RTL)
        assertSamePixels(s) { p ->
            assertEquals("FlatClip has zero TL horn", Color.WHITE, p.at(16f, 10f))
            assertEquals("FollowCurve paints TL horn", Color.RED, p.at(68f, 10f))
            assertEquals("Spinner top arc blue", Color.BLUE, p.at(132f, 10f))
            assertEquals("LTR padding-box stripe blue", Color.BLUE, p.at(11f, 86f))
            assertEquals("RTL Start stripe paints right", Color.BLUE, p.at(101f, 86f))
            assertEquals("Borderless stripe flushes left", Color.BLUE, p.at(114f, 86f))
        }
    }
}
