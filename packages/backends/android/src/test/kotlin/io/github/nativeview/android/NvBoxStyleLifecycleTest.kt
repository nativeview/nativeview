package io.github.nativeview.android

import android.animation.StateListAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.PackedTable
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.host.generated.NvTables.Transform
import io.github.nativeview.host.generated.NvTables.Visual
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.function.IntConsumer

/** What a box style leaves on its view while it changes, and after it is gone. */
class NvBoxStyleLifecycleTest : RendererTestBase() {
    private val widgetKey = Key64.of("test.lifecycle.widget")
    private val paintKey = Key64.of("test.lifecycle.paint")
    private val word = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
    private var frame = 0L

    @After
    fun noShapes() = BoxShapeNative.setTestBackend(null)

    /** One 100 x 80 box styled by [style]; without it the node has no visual row at all. */
    private fun frame(style: (TestScene.(PackedTable) -> Unit)? = null): TestScene {
        val s = TestScene(frameId = ++frame, epoch = 1).node(2, 1, 0f, 0f, 100f, 80f).also { it.dirty = intArrayOf(2) }
        if (style != null) s.style(s.table(Visual.KEY, Visual.WORDS))
        return s
    }

    private fun drawn(w: Int = 100, h: Int = 80): Bitmap {
        layout(root, w, h)
        return Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also { root.draw(Canvas(it)) }
    }

    /** A widget with its own background, elevation, and press animation. */
    private inner class Widget : NvAndroidNativeViewComponent {
        val animator = StateListAnimator()
        override fun tableKey(): Key64 = widgetKey
        override fun clear() {}
        override fun mount(context: Context, nodeId: Int, subtag: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float): View =
            Button(context).apply {
                background = ColorDrawable(Color.LTGRAY)
                stateListAnimator = animator
                elevation = 3f
            }
        override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean) {}
        override fun unmount(view: View, nodeId: Int) {}
    }

    @Test
    fun zIndexUsesChildOrderAndZeroesConflictingHardwareZ() {
        val widget = Widget()
        renderer.registerComponent(widget)
        fun widgetFrame(z: Int?): TestScene {
            val s = TestScene(frameId = ++frame, epoch = 1)
                .node(2, 1, 0f, 0f, 100f, 80f)
                .node(3, 1, 0f, 0f, 100f, 80f)
                .also { it.dirty = intArrayOf(2, 3) }
            val visual = s.table(Visual.KEY, Visual.WORDS)
            s.set(visual, 2, Visual.OPACITY, 1f)
            if (z != null) s.set(visual, 2, Visual.Z_INDEX, z)
            s.set(visual, 3, Visual.OPACITY, 1f).set(visual, 3, Visual.Z_INDEX, 1)
            s.set(s.table(widgetKey, 1), 2, word, 1).primary(2, 1)
            return s
        }
        val first = widgetFrame(null)
        apply(first)
        layout(root, 100, 80)
        val button = view(first, 2)
        val sibling = view(first, 3)
        val container = renderer.contentRoot()
        assertEquals("managed widget elevation is zeroed so Material elevation cannot beat z-index siblings", 0f, button.elevation, 0f)
        assertEquals(0f, button.z, 0f)
        assertNull("stateListAnimator cannot inject competing translationZ", button.stateListAnimator)
        assertEquals(0f, sibling.z, 0f)
        assertTrue("z_index: 1 sibling stacks above Material Button via child order", container.indexOfChild(sibling) > container.indexOfChild(button))

        apply(widgetFrame(5))
        assertEquals("CSS z_index never maps to hardware elevation", 0f, button.z, 0f)
        assertNull(button.stateListAnimator)
        assertTrue("z_index: 5 widget moves above z_index: 1 sibling via child order", container.indexOfChild(button) > container.indexOfChild(sibling))

        apply(widgetFrame(null))
        assertEquals(0f, button.z, 0f)
        assertTrue("clearing z_index returns sibling above widget via child order", container.indexOfChild(sibling) > container.indexOfChild(button))
    }

    @Test
    fun translateZDoesNotReorderSiblings() {
        val s = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 40f, 40f).node(3, 1, 20f, 0f, 40f, 40f)
        val visual = s.table(Visual.KEY, Visual.WORDS)
        s.set(visual, 2, Visual.BACKGROUND, 0xFF0000FF.toInt()).set(visual, 2, Visual.OPACITY, 1f).set(visual, 2, Visual.Z_INDEX, 1)
            .set(visual, 3, Visual.BACKGROUND, 0xFFFF0000.toInt()).set(visual, 3, Visual.OPACITY, 1f)
        s.set(s.table(Transform.KEY, Transform.WORDS), 3, Transform.TRANSLATE_Z, 50f)
        apply(s)
        assertEquals(Color.RED, drawn().getPixel(30, 20))
        assertEquals("all managed views stay at Z=0", 0f, view(s, 2).z, 0f)
        assertEquals("all managed views stay at Z=0", 0f, view(s, 3).z, 0f)
        val contentRoot = renderer.contentRoot()
        assertTrue("touches and painting follow child order", contentRoot.indexOfChild(view(s, 2)) > contentRoot.indexOfChild(view(s, 3)))
    }

    private fun mask(host: FakeFrameHost, id: Int) {
        val bytes = ByteBuffer.allocate(32).order(ByteOrder.LITTLE_ENDIAN)
        bytes.putInt(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR).putFloat(90f).putInt(2)
            .putFloat(0f).putInt(0xFF000000.toInt()).putFloat(1f).putInt(0).flip()
        host.resources[id] = bytes
        host.resourceKinds[id] = NvMaskImageView.KIND
    }

    /** A masked container without a background is drawn only for its mask. */
    @Test
    fun blurKeepsTheMaskAndARemovedStyleTakesItAway() {
        mask(host, 40)
        val focused = frame { visual ->
            set(visual, 2, Visual.OPACITY, 1f).set(visual, 2, Visual.MASK_IMAGE, 40)
                .set(visual, 2, Visual.MIX_BLEND_MODE, NvTables.Values.BlendMode.MULTIPLY)
                .set(visual, 2, Visual.OUTLINE_COLOR, 0xFF0000FF.toInt()).set(visual, 2, Visual.OUTLINE_WIDTH, 2f)
        }
        apply(focused)
        val box = view(focused, 2)
        assertFalse(box.willNotDraw())
        apply(
            frame { visual ->
                set(visual, 2, Visual.OPACITY, 1f).set(visual, 2, Visual.MASK_IMAGE, 40)
                    .set(visual, 2, Visual.MIX_BLEND_MODE, NvTables.Values.BlendMode.MULTIPLY)
            },
        )
        assertFalse("the focus ring goes, the mask stays", box.willNotDraw())
        assertEquals(View.LAYER_TYPE_HARDWARE, box.layerType)

        apply(frame())
        assertEquals("no blend layer without a style", View.LAYER_TYPE_NONE, box.layerType)
        val child = View(context).apply { background = ColorDrawable(Color.RED) }
        (box as ViewGroup).addView(child)
        child.layout(0, 0, 100, 80)
        val pixels = Bitmap.createBitmap(100, 80, Bitmap.Config.ARGB_8888)
        box.draw(Canvas(pixels))
        assertEquals("and no mask", 255, Color.alpha(pixels.getPixel(95, 40)))
    }

    @Test
    fun aPlainBoxIsNotDrawn() {
        val s = frame()
        apply(s)
        assertTrue(view(s, 2).willNotDraw())
    }

    /** The shape alone clips a component, also without a fill, border, or shadow. */
    @Test
    fun aShapeWithoutAnyPaintStillClipsItsComponent() {
        BoxShapeNative.setTestBackend(ConcaveShape)
        host.resources[41] = ByteBuffer.wrap(ConcaveShape.BYTES)
        host.resourceKinds[41] = BoxShapeNative.RESOURCE_KIND
        renderer.registerComponent(object : NvAndroidPaintComponent {
            private val red = Paint().apply { color = Color.RED }
            override fun tableKey(): Key64 = paintKey
            override fun paintLayer(): NvPaintLayer = NvPaintLayer.BEFORE_BORDERS
            override fun clear() {}
            override fun prepareBatch(
                scene: SceneReader, table: TableReader, host: FrameHost, density: Float, fullSync: Boolean, invalidateNode: IntConsumer,
            ) {}
            override fun paint(nodeId: Int, canvas: Canvas, width: Int, height: Int, density: Float) {
                canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), red)
            }
        })
        val s = frame { visual -> set(visual, 2, Visual.OPACITY, 1f).set(visual, 2, Visual.BORDER_SHAPE, 41) }
        s.set(s.table(paintKey, 1), 2, word, 1).primary(2, 1)
        apply(s)
        val pixels = drawn()
        assertEquals("the cutout stays empty", 0, Color.alpha(pixels.getPixel(5, 5)))
        assertEquals(Color.RED, pixels.getPixel(60, 50))
    }

    /** The clip of a scrolling box stands still while its content moves. */
    @Test
    fun aRoundedScrollViewClipsAtItsBoxAtEveryOffset() {
        val s = scene(frameId = 1)
        val visual = s.table(Visual.KEY, Visual.WORDS)
        s.set(visual, 6, Visual.OPACITY, 1f).set(visual, 6, Visual.BORDER_RADIUS, 24f)
            .set(visual, 6, Visual.OVERFLOW_X, NvTables.Values.Overflow.HIDDEN).set(visual, 6, Visual.OVERFLOW_Y, NvTables.Values.Overflow.HIDDEN)
            .set(visual, 7, Visual.OPACITY, 1f).set(visual, 7, Visual.BACKGROUND, 0xFF0000FF.toInt())
        apply(s)
        layout(root, 300, 400)
        val scroller = view(s, 6)
        for (offset in intArrayOf(0, 40, 41)) {
            scroller.scrollTo(0, offset)
            val pixels = Bitmap.createBitmap(300, 400, Bitmap.Config.ARGB_8888).also { root.draw(Canvas(it)) }
            assertEquals("corner at $offset", 0, Color.alpha(pixels.getPixel(12, 152)))
            assertEquals("opposite corner at $offset", 0, Color.alpha(pixels.getPixel(207, 227)))
            assertEquals("content at $offset", Color.RED, pixels.getPixel(110, 190))
        }
    }
}
