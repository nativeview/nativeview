package io.github.nativeview.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.function.IntConsumer

/**
 * Verifies the 128-slot Android component registry, container-capable [NvAndroidPaintView],
 * cross-thread `invalidateNode` main-looper marshalling, table `dirtyOwners`/`detachedOwners`
 * attach/detach transitions, skipped-frame resource refresh, multi-plugin fallback ordering,
 * `byResource` multi-user live removal, and [NvAndroidNativeViewComponent] clickability/background
 * preservation.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvAndroidComponentTest : RendererTestBase() {
    private val paintKey = Key64.of("nv.test.paint")
    private val fgKey = Key64.of("nv.test.fg_paint")
    private val nativeKey = Key64.of("nv.test.native_view")
    private val resPaintKey = Key64.of("nv.test.res_paint")
    private val colorResKind = Key64.of("nv.res.test_color")
    private val colorField = FieldSpec(0, 0, 32, FieldKind.COLOR, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)
    private val tagField = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)

    private class SolidPaintComponent(
        private val key: Key64,
        private val layer: NvPaintLayer,
        private val field: FieldSpec,
    ) : NvAndroidPaintComponent {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
        val colors = HashMap<Int, Int>()
        var prepareCalls = 0
        var lastFullSync = false
        var lastInvalidate: IntConsumer? = null

        override fun tableKey(): Key64 = key
        override fun paintLayer(): NvPaintLayer = layer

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
            for (k in 0 until table.detachedCount()) {
                val id = table.detachedOwner(k)
                if (colors.remove(id) != null) invalidateNode.accept(id)
            }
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

    private class ResourceColorEntry : ResourcePaintTableCache.Entry() {
        var color: Int = 0
    }

    private inner class ResourceColorPaintComponent : NvAndroidPaintComponent {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
        val invalidated = ArrayList<Int>()
        val cache: ResourcePaintTableCache<ResourceColorEntry> = ResourcePaintTableCache(::ResourceColorEntry) { entry, nodeId, table, row, scene, host, force ->
            val resId = table.u32(row, tagField)
            if (resId == entry.resourceId() && !force && !scene.isResourceDirty(resId)) return@ResourcePaintTableCache false
            cache.indexResource(entry, nodeId, resId)
            val buf = if (resId == 0) null else host.resource(resId)
            val next = if (buf != null && host.resourceKind() == colorResKind && buf.remaining() >= 4) {
                buf.duplicate().order(ByteOrder.LITTLE_ENDIAN).getInt()
            } else {
                0
            }
            val changed = entry.color != next
            entry.color = next
            changed
        }

        override fun tableKey(): Key64 = resPaintKey
        override fun clear() = cache.clear()

        override fun prepareBatch(
            scene: SceneReader,
            table: TableReader,
            host: FrameHost,
            density: Float,
            fullSync: Boolean,
            invalidateNode: IntConsumer,
        ) {
            cache.prepareBatch(scene, table, host, fullSync) { id ->
                invalidated.add(id)
                invalidateNode.accept(id)
            }
        }

        override fun paint(nodeId: Int, canvas: Canvas, widthPx: Int, heightPx: Int, density: Float) {
            val e = cache.get(nodeId) ?: return
            if (e.color == 0) return
            paint.color = e.color
            canvas.drawRect(0f, 0f, widthPx.toFloat(), heightPx.toFloat(), paint)
        }
    }

    private fun intBytes(value: Int): ByteBuffer =
        ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(value).apply { flip() }

    private fun renderPixels(v: View, w: Int, h: Int): Bitmap {
        layout(v, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        return bmp
    }

    @Test
    fun paintViewSplitsFillFromBorderAndHostsChildrenNatively() {
        val bgComp = SolidPaintComponent(paintKey, NvPaintLayer.BEFORE_BORDERS, colorField)
        val fgComp = SolidPaintComponent(fgKey, NvPaintLayer.FOREGROUND, colorField)
        renderer.registerComponent(bgComp)
        renderer.registerComponent(fgComp)

        val s = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 12f, 12f, 16f, 16f)
            .node(4, 1, 50f, 0f, 40f, 40f)
            .node(5, 4, 10f, 10f, 20f, 20f)
        val visual = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(visual, 2, NvTables.Visual.BACKGROUND, 0xFF000000.toInt())
            .set(visual, 2, NvTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt())
            .set(visual, 2, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(visual, 2, NvTables.Visual.OPACITY, 1f)
            .set(visual, 3, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(visual, 3, NvTables.Visual.OPACITY, 1f)
            .set(visual, 4, NvTables.Visual.OPACITY, 1f)
            .set(visual, 5, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(visual, 5, NvTables.Visual.OPACITY, 1f)

        val pt = s.table(paintKey, 1)
        s.set(pt, 2, colorField, Color.RED).primary(2, 1)
        val ft = s.table(fgKey, 1)
        s.set(ft, 4, colorField, Color.YELLOW).primary(4, 2)

        apply(s)

        val pv = view(s, 2) as NvAndroidPaintView
        assertEquals("paint view hosts child views inside its FrameLayout", 1, pv.childCount)
        assertSame(view(s, 3), pv.getChildAt(0))
        // Non-interactive paint view stays non-clickable so touch passes through to children.
        assertFalse("non-interactive paint view is not clickable", pv.isClickable)
        assertFalse("non-interactive paint view has no click listener", pv.hasOnClickListeners())

        val bmp = renderPixels(pv, 40, 40)
        assertEquals("border stroke paints cleanly over BeforeBorders", Color.GREEN, bmp.getPixel(1, 20))
        assertEquals("BeforeBorders paints inside border inset", Color.RED, bmp.getPixel(8, 20))
        assertEquals("child view paints cleanly above BeforeBorders", Color.BLUE, bmp.getPixel(20, 20))

        val fgView = view(s, 4) as NvAndroidPaintView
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
        val v2 = s2.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s2.set(v2, 2, NvTables.Visual.BORDER_COLOR, 0xFF00FF00.toInt())
            .set(v2, 2, NvTables.Visual.BORDER_WIDTH, 4f)
            .set(v2, 2, NvTables.Visual.OPACITY, 1f)
            .set(v2, 3, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(v2, 3, NvTables.Visual.OPACITY, 1f)
            .set(v2, 4, NvTables.Visual.OPACITY, 1f)
            .set(v2, 5, NvTables.Visual.BACKGROUND, 0xFFFF0000.toInt())
            .set(v2, 5, NvTables.Visual.OPACITY, 1f)
        val pt2 = s2.table(paintKey, 1)
        s2.set(pt2, 2, colorField, Color.CYAN).primary(2, 1)
        pt2.dirtyOwners(s2.id(2))
        val ft2 = s2.table(fgKey, 1)
        s2.set(ft2, 4, colorField, Color.YELLOW).primary(4, 2)

        apply(s2)
        assertEquals(false, bgComp.lastFullSync)
        assertEquals("delta prepareBatch updated color", Color.CYAN, renderPixels(pv, 40, 40).getPixel(8, 20))
    }

    @Test
    fun offMainInvalidateNodePostsToMainLooperSafely() {
        val bgComp = SolidPaintComponent(paintKey, NvPaintLayer.BEFORE_BORDERS, colorField)
        renderer.registerComponent(bgComp)
        val s = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 20f, 20f)
        val pt = s.table(paintKey, 1)
        s.set(pt, 2, colorField, Color.RED).primary(2, 0)
        apply(s)

        val pv = view(s, 2) as NvAndroidPaintView
        assertEquals(Color.RED, renderPixels(pv, 20, 20).getPixel(10, 10))
        val mainLooper = Shadows.shadowOf(android.os.Looper.getMainLooper())
        mainLooper.idle()

        val done = CountDownLatch(1)
        var workerError: Throwable? = null
        val worker = Thread {
            try {
                bgComp.colors[s.id(2)] = Color.MAGENTA
                bgComp.lastInvalidate!!.accept(s.id(2))
                // Also safe if posted for a non-existent / already-dropped id.
                bgComp.lastInvalidate!!.accept(0x1000099)
            } catch (t: Throwable) {
                workerError = t
            } finally {
                done.countDown()
            }
        }
        worker.start()
        assertTrue(done.await(5, TimeUnit.SECONDS))
        assertNull("off-main invalidateNode must not throw", workerError)
        mainLooper.idle()
        assertEquals("posted main-looper invalidation repaints new color", Color.MAGENTA, renderPixels(pv, 20, 20).getPixel(10, 10))
    }

    @Test
    fun paintComponentAttachAndDetachDeltaSwapsViewAndMidEpochRebindWorks() {
        val bgComp = SolidPaintComponent(paintKey, NvPaintLayer.BEFORE_BORDERS, colorField)
        renderer.registerComponent(bgComp)

        // Frame 1: node 2 is a plain container with child node 3; paint table exists but has no row for node 2.
        val f1 = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 5f, 5f, 10f, 10f)
        f1.table(paintKey, 1)
        val text1 = f1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        f1.set(text1, 3, NvTables.Text.TEXT, "child")
        apply(f1)
        val plainView = view(f1, 2)
        assertTrue("plain container starts as FrameLayout", plainView is FrameLayout && plainView !is NvAndroidPaintView)

        // Frame 2 (delta, empty scene.dirty): table.dirtyOwners attaches paint component to node 2.
        val f2 = TestScene(frameId = 2, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 5f, 5f, 10f, 10f)
            .also { it.dirty = intArrayOf() }
        val pt2 = f2.table(paintKey, 1)
        f2.set(pt2, 2, colorField, Color.RED).primary(2, 0)
        pt2.dirtyOwners(f2.id(2))
        val text2 = f2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        f2.set(text2, 3, NvTables.Text.TEXT, "child")
        apply(f2)
        val paintView = view(f2, 2)
        assertTrue("dirtyOwners swaps FrameLayout into NvAndroidPaintView", paintView is NvAndroidPaintView)
        assertEquals("child view preserved inside NvAndroidPaintView", 1, (paintView as ViewGroup).childCount)
        assertEquals(Color.RED, renderPixels(paintView, 40, 40).getPixel(30, 30))

        // Frame 3 (delta, empty scene.dirty): table.detachedOwners swaps back to plain FrameLayout cleanly.
        val f3 = TestScene(frameId = 3, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .node(3, 2, 5f, 5f, 10f, 10f)
            .also { it.dirty = intArrayOf() }
        val pt3 = f3.table(paintKey, 1)
        pt3.detachedOwners(f3.id(2))
        val text3 = f3.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        f3.set(text3, 3, NvTables.Text.TEXT, "child")
        apply(f3)
        val restored = view(f3, 2)
        assertTrue("detachedOwners tears down back to plain FrameLayout", restored is FrameLayout && restored !is NvAndroidPaintView)
        assertEquals("child view relinked into restored FrameLayout", 1, (restored as ViewGroup).childCount)

        // Frame 4 (mid-epoch registration): registering fgComp triggers full sync fallback on FRAME_NEXT.
        val fgComp = SolidPaintComponent(fgKey, NvPaintLayer.FOREGROUND, colorField)
        renderer.registerComponent(fgComp)
        val f4 = TestScene(frameId = 4, epoch = 1)
            .node(2, 1, 0f, 0f, 40f, 40f)
            .also { it.dirty = intArrayOf() }
        f4.table(paintKey, 1)
        val ft4 = f4.table(fgKey, 1)
        f4.set(ft4, 2, colorField, Color.GREEN).primary(2, 1)
        apply(f4)
        assertTrue("mid-epoch registerComponent triggered full sync", fgComp.lastFullSync)
        assertTrue(view(f4, 2) is NvAndroidPaintView)
        assertEquals(Color.GREEN, renderPixels(view(f4, 2), 40, 40).getPixel(20, 20))
    }

    @Test
    fun multiPluginFallbackOrderingRespectsRegistrationOrderAndFallback() {
        val compFirst = SolidPaintComponent(fgKey, NvPaintLayer.FOREGROUND, colorField)
        val compSecond = SolidPaintComponent(paintKey, NvPaintLayer.BEFORE_BORDERS, colorField)
        // Register fgKey FIRST (published at higher slot 1) and paintKey SECOND (published at lower slot 0).
        renderer.registerComponent(compFirst)
        renderer.registerComponent(compSecond)

        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 30f, 30f)
        val tLow = f1.table(paintKey, 1) // slot 0
        val tHigh = f1.table(fgKey, 1)   // slot 1
        // Leave primarySlot = PRIMARY_SLOT_NONE on node 2 while attaching BOTH tables.
        f1.set(tLow, 2, colorField, Color.RED)
            .set(tHigh, 2, colorField, Color.BLUE)
        apply(f1)
        val pv1 = view(f1, 2) as NvAndroidPaintView
        assertSame("registration order beats lower slot index on multi-bit tie", compFirst, pv1.component())
        assertEquals(Color.BLUE, renderPixels(pv1, 30, 30).getPixel(15, 15))

        // Frame 2: detach fgKey -> node 2 falls back to compSecond cleanly.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 30f, 30f).also { it.dirty = intArrayOf() }
        val tLow2 = f2.table(paintKey, 1)
        val tHigh2 = f2.table(fgKey, 1)
        f2.set(tLow2, 2, colorField, Color.RED)
        tHigh2.detachedOwners(f2.id(2))
        apply(f2)
        val pv2 = view(f2, 2) as NvAndroidPaintView
        assertSame("detaching primary plugin falls back to secondary plugin", compSecond, pv2.component())
        assertEquals(Color.RED, renderPixels(pv2, 30, 30).getPixel(15, 15))
    }

    @Test
    fun resourcePaintCacheHandlesMultiUserLiveRemovalSkippedFrameAndCombinedDirtySets() {
        val comp = ResourceColorPaintComponent()
        renderer.registerComponent(comp)
        host.resources[10] = intBytes(Color.RED)
        host.resourceKinds[10] = colorResKind
        host.resources[11] = intBytes(Color.YELLOW)
        host.resourceKinds[11] = colorResKind

        // Frame 1: nodes 2 and 3 both share resource 10.
        val f1 = TestScene(frameId = 1, epoch = 1)
            .node(2, 1, 0f, 0f, 20f, 20f)
            .node(3, 1, 25f, 0f, 20f, 20f)
        val t1 = f1.table(resPaintKey, 1)
        f1.set(t1, 2, tagField, 10).primary(2, 0)
            .set(t1, 3, tagField, 10).primary(3, 0)
        apply(f1)
        assertEquals(Color.RED, renderPixels(view(f1, 2), 20, 20).getPixel(10, 10))
        assertEquals(Color.RED, renderPixels(view(f1, 3), 20, 20).getPixel(10, 10))

        // Frame 2 (delta): resource 10 changes to GREEN; node 2 switches to resource 11 during byResource
        // iteration (no dirtyIndices/dirtyOwners!), mutating byResource[10] live. Node 3 must NOT be skipped!
        host.resources[10] = intBytes(Color.GREEN)
        val f2 = TestScene(frameId = 2, epoch = 1)
            .node(2, 1, 0f, 0f, 20f, 20f)
            .node(3, 1, 25f, 0f, 20f, 20f)
            .also {
                it.dirty = intArrayOf()
                it.dirtyResources.add(10)
            }
        val t2 = f2.table(resPaintKey, 1)
        f2.set(t2, 2, tagField, 11).primary(2, 0)
            .set(t2, 3, tagField, 10).primary(3, 0)
        apply(f2)
        assertEquals("node 2 re-indexed to resource 11", Color.YELLOW, renderPixels(view(f2, 2), 20, 20).getPixel(10, 10))
        assertEquals("node 3 was NOT skipped during live byResource removal", Color.GREEN, renderPixels(view(f2, 3), 20, 20).getPixel(10, 10))

        // Frame 3 (delta): tableDirty > 0 (node 2) AND scene.dirtyIndices has node 3 -> BOTH must sync!
        host.resources[12] = intBytes(Color.CYAN)
        host.resourceKinds[12] = colorResKind
        host.resources[13] = intBytes(Color.MAGENTA)
        host.resourceKinds[13] = colorResKind
        val f3 = TestScene(frameId = 3, epoch = 1)
            .node(2, 1, 0f, 0f, 20f, 20f)
            .node(3, 1, 25f, 0f, 20f, 20f)
            .also { it.dirty = intArrayOf(3) }
        val t3 = f3.table(resPaintKey, 1)
        f3.set(t3, 2, tagField, 12).primary(2, 0)
            .set(t3, 3, tagField, 13).primary(3, 0)
        t3.dirtyOwners(f3.id(2))
        apply(f3)
        assertEquals("table.dirtyOwners synced node 2", Color.CYAN, renderPixels(view(f3, 2), 20, 20).getPixel(10, 10))
        assertEquals("scene.dirtyIndices synced node 3 even when tableDirty > 0", Color.MAGENTA, renderPixels(view(f3, 3), 20, 20).getPixel(10, 10))

        // Frame 5 (skipped frame -> !incremental fullSync): resource 12 mutates in place without dirtyResources.
        host.resources[12] = intBytes(Color.BLUE)
        val f5 = TestScene(frameId = 5, epoch = 1)
            .node(2, 1, 0f, 0f, 20f, 20f)
            .node(3, 1, 25f, 0f, 20f, 20f)
            .also { it.dirty = intArrayOf() }
        val t5 = f5.table(resPaintKey, 1)
        f5.set(t5, 2, tagField, 12).primary(2, 0)
            .set(t5, 3, tagField, 13).primary(3, 0)
        apply(f5)
        assertEquals("skipped-frame fullSync refreshes mutated resource", Color.BLUE, renderPixels(view(f5, 2), 20, 20).getPixel(10, 10))
    }

    @Test
    fun nativeViewComponentPreservesOwnClickHandlerAndDefaultBackground() {
        var nativeClicks = 0
        val defaultBg = ColorDrawable(Color.LTGRAY)
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = nativeKey
            override fun clear() {}
            override fun mount(
                context: Context,
                nodeId: Int,
                subtag: Int,
                scene: SceneReader,
                table: TableReader,
                host: FrameHost,
                density: Float,
            ): View = Button(context).apply {
                background = defaultBg
                setOnClickListener { nativeClicks++ }
            }

            override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean) {}
            override fun unmount(view: View, nodeId: Int) {}
        }
        renderer.registerComponent(comp)

        // Frame 1: native view has no NV background and is not NV-pressable -> keeps native listener & background.
        val f1 = TestScene(frameId = 1, epoch = 1).node(2, 1, 0f, 0f, 80f, 40f)
        val t1 = f1.table(nativeKey, 1)
        f1.set(t1, 2, tagField, 1).primary(2, 0)
        apply(f1)
        val btn = view(f1, 2) as Button
        assertSame("native default background preserved when NV has no visual row", defaultBg, btn.background)
        assertTrue("native clickability preserved", btn.isClickable)
        assertTrue("native click handler still fires", btn.performClick())
        assertEquals(1, nativeClicks)

        // Frame 2: visual row exists with transparent background -> still preserves native default background.
        val f2 = TestScene(frameId = 2, epoch = 1).node(2, 1, 0f, 0f, 80f, 40f).also { it.dirty = intArrayOf(2) }
        val t2 = f2.table(nativeKey, 1)
        f2.set(t2, 2, tagField, 1).primary(2, 0)
        val v2 = f2.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        f2.set(v2, 2, NvTables.Visual.OPACITY, 1f)
        apply(f2)
        assertSame("native default background preserved when visual row has no fill/border/radius", defaultBg, btn.background)
        assertTrue(btn.performClick())
        assertEquals(2, nativeClicks)

        // Frame 3: NV applies an explicit background, then Frame 4 removes it -> NV background is cleared cleanly.
        val f3 = TestScene(frameId = 3, epoch = 1).node(2, 1, 0f, 0f, 80f, 40f).also { it.dirty = intArrayOf(2) }
        val t3 = f3.table(nativeKey, 1)
        f3.set(t3, 2, tagField, 1).primary(2, 0)
        val v3 = f3.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        f3.set(v3, 2, NvTables.Visual.BACKGROUND, 0xFF0000FF.toInt()).set(v3, 2, NvTables.Visual.OPACITY, 1f)
        apply(f3)
        assertTrue("explicit NV background replaces default drawable", btn.background !== defaultBg && btn.background != null)

        val f4 = TestScene(frameId = 4, epoch = 1).node(2, 1, 0f, 0f, 80f, 40f).also { it.dirty = intArrayOf(2) }
        val t4 = f4.table(nativeKey, 1)
        f4.set(t4, 2, tagField, 1).primary(2, 0)
        apply(f4)
        assertNull("clearing previously attached NV background removes it", btn.background)
    }

    @Test
    fun nativeViewComponentLifecycleHandlesMountSubtagSyncAndUnmount() {
        val log = ArrayList<String>()
        val comp = object : NvAndroidNativeViewComponent {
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

            override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean) {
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
                val text = s.table(NvTables.Text.KEY, NvTables.Text.WORDS)
                s.set(text, 3, NvTables.Text.TEXT, "child")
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
