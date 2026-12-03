package dev.nve.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import dev.nve.host.FieldKind
import dev.nve.host.FieldSpec
import dev.nve.host.FrameHost
import dev.nve.host.Key64
import dev.nve.host.OptEncoding
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.function.IntConsumer

/**
 * Verifies the zero-overhead 128-slot Android component registry, container-capable
 * [NveAndroidPaintView] split fill/border drawing (`BEFORE_BORDERS` behind border, `FOREGROUND`
 * above children), table-major `prepareBatch` (`dirtyOwners` / `detachedOwners` / async
 * `invalidateNode`), and [NveAndroidNativeViewComponent] mount/subtag/sync/unmount lifecycle.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NveAndroidComponentTest : RendererTestBase() {
    private val paintKey = Key64.of("nve.test.paint")
    private val fgKey = Key64.of("nve.test.fg_paint")
    private val nativeKey = Key64.of("nve.test.native_view")
    private val colorField = FieldSpec(0, 0, 32, FieldKind.COLOR, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
    private val tagField = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)

    private class SolidPaintComponent(
        private val key: Key64,
        private val layer: NvePaintLayer,
        private val field: FieldSpec,
    ) : NveAndroidPaintComponent {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
        val colors = HashMap<Int, Int>()
        var prepareCalls = 0
        var lastFullSync = false
        var lastInvalidate: IntConsumer? = null

        override fun tableKey(): Key64 = key
        override fun paintLayer(): NvePaintLayer = layer

        override fun clear() {
            colors.clear()
        }

        override fun prepareBatch(
            scene: SceneReader,
            table: TableReader,
            host: FrameHost,
            density: Float,
            fullSync: Boolean,
            invalidateNode: IntConsumer,
        ) {
            prepareCalls++
            lastFullSync = fullSync
            lastInvalidate = invalidateNode
            if (fullSync) {
                colors.clear()
                for (r in 0 until table.rowCount()) {
                    val owner = table.owner(r)
                    colors[owner] = table.color(r, field)
                }
                return
            }
            for (k in 0 until scene.removedCount()) colors.remove(scene.removedId(k))
            for (k in 0 until table.detachedCount()) colors.remove(table.detachedOwner(k))
            for (k in 0 until table.dirtyCount()) {
                val owner = table.dirtyOwner(k)
                val row = table.rowOf(owner)
                if (row >= 0) {
                    colors[owner] = table.color(row, field)
                    invalidateNode.accept(owner)
                }
            }
        }

        override fun paint(nodeId: Int, canvas: Canvas, widthPx: Int, heightPx: Int, density: Float) {
            val argb = colors[nodeId] ?: return
            paint.color = argb
            canvas.drawRect(0f, 0f, widthPx.toFloat(), heightPx.toFloat(), paint)
        }
    }

    private fun renderPixels(v: View, w: Int, h: Int): Bitmap {
        layout(v, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        return bmp
    }

    @Test
    fun paintViewSplitsFillFromBorderAndHostsChildrenNatively() {
        val bgComp = SolidPaintComponent(paintKey, NvePaintLayer.BEFORE_BORDERS, colorField)
        val fgComp = SolidPaintComponent(fgKey, NvePaintLayer.FOREGROUND, colorField)
        renderer.registerComponent(bgComp)
        renderer.registerComponent(fgComp)

        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 12f, 12f, 16f, 16f)
            .node(4, 1, 50f, 0f, 40f, 40f)
            .node(5, 4, 10f, 10f, 20f, 20f)
        val visual = s.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        // Node 2: BeforeBorders RED paint + 4px GREEN border + BLUE child box at (12,12..28,28).
        s.set(visual, 2, NveTables.Visual.BACKGROUND, 0xFF000000.toInt())
            .set(visual, 2, NveTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt()) // green in RGBA
            .set(visual, 2, NveTables.Visual.BORDER_WIDTH, 4f)
            .set(visual, 2, NveTables.Visual.OPACITY, 1f)
            .set(visual, 3, NveTables.Visual.BACKGROUND, 0xFFFF0000.toInt()) // blue in RGBA
            .set(visual, 3, NveTables.Visual.OPACITY, 1f)
            // Node 4: Foreground YELLOW paint over a BLUE child at (10,10..30,30).
            .set(visual, 4, NveTables.Visual.OPACITY, 1f)
            .set(visual, 5, NveTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(visual, 5, NveTables.Visual.OPACITY, 1f)

        val pt = s.table(paintKey, 1)
        s.set(pt, 2, colorField, Color.RED).primary(2, 1)
        val ft = s.table(fgKey, 1)
        s.set(ft, 4, colorField, Color.YELLOW).primary(4, 2)

        apply(s)

        val pv = view(s, 2) as NveAndroidPaintView
        assertEquals("paint view hosts child views inside its FrameLayout", 1, pv.childCount)
        assertSame(view(s, 3), pv.getChildAt(0))
        val bmp = renderPixels(pv, 40, 40)
        assertEquals("border stroke paints cleanly over BeforeBorders", Color.GREEN, bmp.getPixel(1, 20))
        assertEquals("BeforeBorders paints inside border inset", Color.RED, bmp.getPixel(8, 20))
        assertEquals("child view paints cleanly above BeforeBorders", Color.BLUE, bmp.getPixel(20, 20))

        val fgView = view(s, 4) as NveAndroidPaintView
        assertEquals(1, fgView.childCount)
        val fgBmp = renderPixels(fgView, 40, 40)
        assertEquals("Foreground paints above child views", Color.YELLOW, fgBmp.getPixel(20, 20))

        // Delta frame: table.dirtyOwners drives prepareBatch and updates paint color.
        val s2 = TestScene(frameId = 2, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 12f, 12f, 16f, 16f)
            .node(4, 1, 50f, 0f, 40f, 40f)
            .node(5, 4, 10f, 10f, 20f, 20f)
        s2.dirty = intArrayOf()
        val v2 = s2.table(NveTables.Visual.KEY, NveTables.Visual.WORDS)
        s2.set(v2, 2, NveTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt())
            .set(v2, 2, NveTables.Visual.BORDER_WIDTH, 4f)
            .set(v2, 2, NveTables.Visual.OPACITY, 1f)
            .set(v2, 3, NveTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(v2, 3, NveTables.Visual.OPACITY, 1f)
            .set(v2, 4, NveTables.Visual.OPACITY, 1f)
            .set(v2, 5, NveTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(v2, 5, NveTables.Visual.OPACITY, 1f)
        val pt2 = s2.table(paintKey, 1)
        s2.set(pt2, 2, colorField, Color.CYAN).primary(2, 1)
        pt2.dirtyOwners(s2.id(2))
        val ft2 = s2.table(fgKey, 1)
        s2.set(ft2, 4, colorField, Color.YELLOW).primary(4, 2)

        apply(s2)
        assertEquals(false, bgComp.lastFullSync)
        assertEquals("delta prepareBatch updated color", Color.CYAN, renderPixels(pv, 40, 40).getPixel(8, 20))

        // Async invalidateNode callback schedules view redraw cleanly.
        bgComp.colors[s2.id(2)] = Color.MAGENTA
        bgComp.lastInvalidate!!.accept(s2.id(2))
        assertEquals("async invalidateNode repaints new color", Color.MAGENTA, renderPixels(pv, 40, 40).getPixel(8, 20))
    }

    @Test
    fun nativeViewComponentLifecycleHandlesMountSubtagSyncAndUnmount() {
        val log = ArrayList<String>()
        val comp = object : NveAndroidNativeViewComponent {
            override fun tableKey(): Key64 = nativeKey
            override fun clear() { log.add("clear") }
            override fun subtag(scene: SceneReader, table: TableReader, nodeIndex: Int): Int =
                table.u32(scene.rowOf(table, nodeIndex), tagField)

            override fun mount(
                context: Context,
                nodeId: Int,
                subtag: Int,
                scene: SceneReader,
                table: TableReader,
                host: FrameHost,
                density: Float,
            ): View {
                log.add("mount:$nodeId:$subtag")
                return FrameLayout(context).apply { tag = "native-$subtag" }
            }

            override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float) {
                log.add("sync:$nodeId")
            }

            override fun unmount(view: View, nodeId: Int) {
                log.add("unmount:$nodeId")
            }

            override fun childContainer(view: View): ViewGroup = view as ViewGroup
        }
        renderer.registerComponent(comp)

        fun buildScene(frameId: Long, subtag: Int, includeNode: Boolean = true): TestScene {
            val s = TestScene(frameId = frameId, epoch = 1)
            if (includeNode) {
                s.node(2, 1, 0f, 0f, 50f, 50f).node(3, 2, 0f, 0f, 20f, 20f)
                val t = s.table(nativeKey, 1)
                s.set(t, 2, tagField, subtag).primary(2, 0)
                val text = s.table(NveTables.Text.KEY, NveTables.Text.WORDS)
                s.set(text, 3, NveTables.Text.TEXT, "child")
            }
            return s
        }

        val f1 = buildScene(1, subtag = 1)
        apply(f1)
        val v1 = view(f1, 2) as FrameLayout
        assertEquals(1, v1.childCount)
        assertTrue(v1.getChildAt(0) is TextView)

        val f2 = buildScene(2, subtag = 1).also { it.dirty = intArrayOf(2) }
        apply(f2)
        assertSame("same subtag reuses native view", v1, view(f2, 2))

        val f3 = buildScene(3, subtag = 2).also { it.dirty = intArrayOf(2) }
        apply(f3)
        assertTrue("new subtag remounts native view", view(f3, 2) !== v1)

        val f4 = buildScene(4, subtag = 2, includeNode = false).also {
            it.dirty = intArrayOf()
            it.removed.add(f3.id(2))
            it.removed.add(f3.id(3))
        }
        apply(f4)
        val id2 = f1.id(2)
        assertEquals(
            listOf("clear", "mount:$id2:1", "sync:$id2", "unmount:$id2", "mount:$id2:2", "unmount:$id2"),
            log,
        )
    }
}
