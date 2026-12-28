package io.github.nativeview.android

import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import io.github.nativeview.android.internal.NvViewStyle
import io.github.nativeview.host.FieldKind
import io.github.nativeview.host.FieldSpec
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.OptEncoding
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.host.generated.NvTables.Interaction
import io.github.nativeview.host.generated.NvTables.Layout
import io.github.nativeview.host.generated.NvTables.Scroll
import io.github.nativeview.host.generated.NvTables.Text
import io.github.nativeview.host.generated.NvTables.Visual
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.Robolectric
import java.util.function.IntConsumer

/** Edge-case TDD parity tests for CSS 2.1 Appendix E stacking on Android Views. */
class NvStackingParityTest : RendererTestBase() {
    private val word = FieldSpec(0, 0, 32, FieldKind.U32, OptEncoding.REQUIRED, FieldSpec.NO_WORD, FieldSpec.NO_WORD, false)

    @Test
    fun parentDisplayToggleBlockToFlexReclassifiesChildrenWithoutDirtyingChild() {
        // Isolated SC Container(2) -> [A(3, z=5, static), B(4)], plus
        // Non-SC Wrapper(5) -> C(6, z=5, static) + RootSib(7).
        // Flipping display Block <-> Flex (only containers 2 & 5 dirty!) must re-classify children A & C.
        fun build(frameId: Long, display: Int, dirty: IntArray? = null): TestScene {
            val s = TestScene(capacity = 10, frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 200f, 100f)
                .node(3, 2, 0f, 0f, 80f, 80f)
                .node(4, 2, 10f, 0f, 80f, 80f)
                .node(5, 1, 0f, 110f, 200f, 60f)
                .node(6, 5, 10f, 120f, 60f, 30f)
                .node(7, 1, 0f, 110f, 200f, 60f)
            if (dirty != null) s.dirty = dirty
            val lt = s.table(Layout.KEY, Layout.WORDS)
            s.set(lt, 2, Layout.DISPLAY, display)
            s.set(lt, 5, Layout.DISPLAY, display)
            val vt = s.table(Visual.KEY, Visual.WORDS)
            s.set(vt, 2, Visual.OPACITY, 1f).set(vt, 2, Visual.ISOLATION, NvTables.Values.Isolation.ISOLATE)
            s.set(vt, 3, Visual.OPACITY, 1f).set(vt, 3, Visual.Z_INDEX, 5)
            s.set(vt, 5, Visual.OPACITY, 1f)
            s.set(vt, 6, Visual.OPACITY, 1f).set(vt, 6, Visual.Z_INDEX, 5)
            return s
        }

        val f1 = build(1L, NvTables.Values.Display.BLOCK)
        apply(f1)
        val box = view(f1, 2) as ViewGroup
        val a = view(f1, 3)
        val b = view(f1, 4)
        val wrap = view(f1, 5) as ViewGroup
        val c = view(f1, 6)
        assertTrue("under display:block, static z-index is ignored so B paints above A", box.indexOfChild(b) > box.indexOfChild(a))
        assertSame("under display:block, C stays inside Wrapper", wrap, c.parent)

        val f2 = build(2L, NvTables.Values.Display.FLEX, dirty = intArrayOf(2, 5))
        apply(f2)
        assertTrue("after isolated parent flips to flex (only parent dirty), A(z=5) moves above B", box.indexOfChild(a) > box.indexOfChild(b))
        assertSame("after non-SC wrapper flips to flex (only wrapper dirty), C(z=5) promotes to contentRoot", renderer.contentRoot(), c.parent)

        val f3 = build(3L, NvTables.Values.Display.BLOCK, dirty = intArrayOf(2, 5))
        apply(f3)
        assertTrue("flipping back to block restores static order (B above A)", box.indexOfChild(b) > box.indexOfChild(a))
        assertSame("flipping back to block un-promotes C back to Wrapper", wrap, c.parent)
    }

    @Test
    fun promotedChildPreservesLogicalDisabledAncestorState() {
        fun build(frameId: Long, wrapperDisabled: Boolean, dirty: IntArray? = null): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 100f, 60f) // static wrapper
                .node(3, 2, 10f, 10f, 60f, 40f) // promoted child (z=5)
                .node(4, 1, 0f, 0f, 100f, 60f) // later sibling
            if (dirty != null) s.dirty = dirty
            val vt = s.table(Visual.KEY, Visual.WORDS)
            s.set(vt, 3, Visual.Z_INDEX, 5)
            val it = s.table(Interaction.KEY, Interaction.WORDS)
            s.set(it, 2, Interaction.DISABLED, if (wrapperDisabled) 1 else 0)
            s.setEvents(it, 3, Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.set(it, 3, Interaction.FOCUSABLE, 1)
            return s
        }

        val f1 = build(1L, wrapperDisabled = true)
        apply(f1)
        val wrapper = view(f1, 2)
        val child = view(f1, 3)
        assertSame("child is promoted into contentRoot", renderer.contentRoot(), child.parent)
        assertNotSame(wrapper, child.parent)
        assertTrue("NvViewStyle walks logical parent and sees disabled wrapper", NvViewStyle.isSubtreeDisabled(child, root))
        assertTrue("NvControlViews walks logical parent and sees disabled wrapper", NvControlViews.isSubtreeDisabled(child))
        assertFalse("focusNode rejects logically disabled promoted view", renderer.focusNode(f1.id(3), host))
        child.performClick()
        assertEquals("clicking logically disabled promoted view emits no press", 0, host.rings.size)

        val f2 = build(2L, wrapperDisabled = false, dirty = intArrayOf(2, 3))
        apply(f2)
        assertFalse("clearing wrapper disabled re-enables logical subtree", NvViewStyle.isSubtreeDisabled(child, root))
        child.performClick()
        assertEquals("press now fires once wrapper is enabled", 1, host.rings.size)
    }

    @Test
    fun borderShapeWithOverflowVisibleDoesNotTrapPromotedChild() {
        val s = TestScene(capacity = 8, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 60f)
            .node(3, 2, 10f, 10f, 60f, 40f)
            .node(4, 1, 0f, 0f, 100f, 60f)
        val vt = s.table(Visual.KEY, Visual.WORDS)
        s.set(vt, 2, Visual.OPACITY, 1f)
            .set(vt, 2, Visual.BORDER_SHAPE, 99)
            .set(vt, 2, Visual.OVERFLOW_X, NvTables.Values.Overflow.VISIBLE)
            .set(vt, 2, Visual.OVERFLOW_Y, NvTables.Values.Overflow.VISIBLE)
        s.set(vt, 3, Visual.OPACITY, 1f).set(vt, 3, Visual.Z_INDEX, 5)
        apply(s)
        val child = view(s, 3)
        assertSame("border_shape alone with overflow:visible must NOT trap promoted child", renderer.contentRoot(), child.parent)
    }

    @Test
    fun glassNativeContainerStopsAtHostAndBeforeBordersPaintComponentPassesThrough() {
        val glassKey = Key64.of("nv.glass")
        val paintKey = Key64.of("test.stacking.paint.before")
        val glassContentByView = HashMap<View, FrameLayout>()
        renderer.registerComponent(object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = glassKey
            override fun clear() {}
            override fun mount(context: Context, nodeId: Int, subtag: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float): View {
                val outer = FrameLayout(context)
                val inner = FrameLayout(context)
                outer.addView(inner)
                glassContentByView[outer] = inner
                return outer
            }
            override fun childContainer(view: View): ViewGroup? = glassContentByView[view]
            override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean) {}
            override fun unmount(view: View, nodeId: Int) {}
        })
        renderer.registerComponent(object : NvAndroidPaintComponent {
            override fun tableKey(): Key64 = paintKey
            override fun paintLayer(): NvPaintLayer = NvPaintLayer.BEFORE_BORDERS
            override fun clear() {}
            override fun prepareBatch(scene: SceneReader, table: TableReader, host: FrameHost, density: Float, fullSync: Boolean, invalidateNode: IntConsumer) {}
            override fun paint(nodeId: Int, canvas: Canvas, width: Int, height: Int, density: Float) {}
        })

        // Glass(2) -> Wrapper(3) -> PromotedInGlass(4, z=2) + GlassSib(5)
        // PaintWrap(6, BEFORE_BORDERS, non-SC) -> EscapingChild(7, z=3) + RootSib(8)
        val s = TestScene(capacity = 12, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 10f, 10f, 80f, 40f)
            .node(4, 3, 20f, 15f, 40f, 20f)
            .node(5, 2, 10f, 10f, 80f, 40f)
            .node(6, 1, 0f, 110f, 100f, 60f)
            .node(7, 6, 10f, 120f, 40f, 20f)
            .node(8, 1, 0f, 110f, 100f, 60f)
        val vt = s.table(Visual.KEY, Visual.WORDS)
        s.set(vt, 4, Visual.Z_INDEX, 2)
        s.set(vt, 7, Visual.Z_INDEX, 3)
        val gt = s.table(glassKey, 1)
        s.set(gt, 2, word, 1).primary(2, 1)
        val pt = s.table(paintKey, 1)
        s.set(pt, 6, word, 1).primary(6, 2)
        apply(s)

        val glassInner = glassContentByView[view(s, 2)]!!
        val inGlass = view(s, 4)
        val glassSib = view(s, 5)
        assertSame("nv.glass hosts promoted grandchild inside its childContainer (StopAtHost)", glassInner, inGlass.parent)
        assertTrue("promoted child paints above wrapper sibling inside glass", glassInner.indexOfChild(inGlass) > glassInner.indexOfChild(glassSib))

        val escaping = view(s, 7)
        val rootSib = view(s, 8)
        assertSame("BEFORE_BORDERS paint component lets z-index child pass through to root", renderer.contentRoot(), escaping.parent)
        assertTrue(renderer.contentRoot().indexOfChild(escaping) > renderer.contentRoot().indexOfChild(rootSib))
    }

    @Test
    fun restackingContainerIsNonDestructiveAndPreservesWindowAttachment() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val winRoot = FrameLayout(activity)
        activity.setContentView(winRoot)
        val winRenderer = NvSceneRenderer(activity, winRoot, 1f)

        val probeKey = Key64.of("test.stacking.attach.probe")
        var detachCount = 0
        class ProbeView(ctx: Context) : View(ctx) {
            override fun onDetachedFromWindow() {
                detachCount++
                super.onDetachedFromWindow()
            }
        }
        winRenderer.registerComponent(object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = probeKey
            override fun clear() {}
            override fun mount(context: Context, nodeId: Int, subtag: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float): View =
                ProbeView(context)
            override fun sync(view: View, nodeId: Int, scene: SceneReader, table: TableReader, host: FrameHost, density: Float, full: Boolean) {}
            override fun unmount(view: View, nodeId: Int) {}
        })

        fun build(frameId: Long, zProbe: Int, zOther: Int): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 100f, 50f)
                .node(3, 1, 0f, 0f, 100f, 50f)
                .also { it.dirty = intArrayOf(2, 3) }
            val vt = s.table(Visual.KEY, Visual.WORDS)
            s.set(vt, 2, Visual.Z_INDEX, zProbe)
            s.set(vt, 3, Visual.Z_INDEX, zOther)
            val pt = s.table(probeKey, 1)
            s.set(pt, 2, word, 1).primary(2, 1)
            return s
        }

        val f1 = build(1L, 0, 1)
        winRenderer.apply(f1.reader(), host)
        val probe = winRenderer.viewOf(f1.id(2))!!
        val other = winRenderer.viewOf(f1.id(3))!!
        val content = winRenderer.contentRoot()
        assertTrue(probe.isAttachedToWindow)
        assertTrue(content.indexOfChild(other) > content.indexOfChild(probe))
        assertEquals(0, detachCount)

        // Swap stacking order twice: probe must reorder without ever detaching from window.
        winRenderer.apply(build(2L, 5, 1).reader(), host)
        assertTrue("probe moved above other", content.indexOfChild(probe) > content.indexOfChild(other))
        assertEquals("restack must not detach views", 0, detachCount)

        winRenderer.apply(build(3L, 0, 5).reader(), host)
        assertTrue("probe moved back behind other", content.indexOfChild(other) > content.indexOfChild(probe))
        assertEquals("second restack must not detach views", 0, detachCount)
    }

    @Test
    fun ownTextRanksAfterNegativeChildrenAndBeforePositiveChildren() {
        // Isolated SC Container(2) has own text + children: neg(3, z=-1), static(4), pos(5, z=1).
        val s = TestScene(capacity = 8, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 60f, 40f)
            .node(4, 2, 10f, 0f, 60f, 40f)
            .node(5, 2, 20f, 0f, 60f, 40f)
        val tt = s.table(Text.KEY, Text.WORDS)
        s.set(tt, 2, Text.TEXT, "OwnLabel")
        val vt = s.table(Visual.KEY, Visual.WORDS)
        s.set(vt, 2, Visual.OPACITY, 1f).set(vt, 2, Visual.ISOLATION, NvTables.Values.Isolation.ISOLATE)
        s.set(vt, 3, Visual.OPACITY, 1f).set(vt, 3, Visual.Z_INDEX, -1)
        s.set(vt, 5, Visual.OPACITY, 1f).set(vt, 5, Visual.Z_INDEX, 1)
        apply(s)

        val parent = view(s, 2) as ViewGroup
        val neg = view(s, 3)
        val norm = view(s, 4)
        val pos = view(s, 5)
        val ownText = renderer.node(s.id(2))!!.ownText!!
        assertEquals(4, parent.childCount)
        assertTrue("z=-1 behind ownText", parent.indexOfChild(neg) < parent.indexOfChild(ownText))
        assertTrue("ownText behind static child (preserves touch dispatch to inline-block children)", parent.indexOfChild(ownText) < parent.indexOfChild(norm))
        assertTrue("static child behind z=1", parent.indexOfChild(norm) < parent.indexOfChild(pos))
    }

    @Test
    fun scrollHostPromotionAndUnpromotionRecomputesCoordinatesAndLaysOutSynchronously() {
        // Scroll(2, vertical) -> Wrapper(3) -> Child(4, z=5 -> auto).
        fun build(frameId: Long, wrapY: Float, childX: Float, childY: Float, childZ: Int?, dirty: IntArray? = null, moved: IntArray? = null): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 200f, 200f)
                .node(3, 2, 0f, wrapY, 200f, 100f)
                .node(4, 3, childX, childY, 50f, 30f)
            if (dirty != null) s.dirty = dirty
            if (moved != null) s.moved = moved
            val st = s.table(Scroll.KEY, Scroll.WORDS)
            s.set(st, 2, Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL)
            if (childZ != null) {
                val vt = s.table(Visual.KEY, Visual.WORDS)
                s.set(vt, 4, Visual.Z_INDEX, childZ)
            }
            return s
        }

        val f1 = build(1L, wrapY = 40f, childX = 10f, childY = 50f, childZ = 5)
        apply(f1)
        layout(root, 200, 200)
        val scrollContent = renderer.node(f1.id(2))!!.content!!
        val wrapper = view(f1, 3) as ViewGroup
        val child = view(f1, 4)
        assertSame("child promoted into scroll content", scrollContent, child.parent)
        val lp1 = child.layoutParams as FrameLayout.LayoutParams
        assertEquals(10, lp1.leftMargin)
        assertEquals(50, lp1.topMargin)
        assertEquals("laid out at promoted margin", 50, child.top)

        // Frame 2: wrapper moves to y=90, child moves to (15, 110) and un-promotes -> local (15, 20).
        val f2 = build(2L, wrapY = 90f, childX = 15f, childY = 110f, childZ = null, dirty = intArrayOf(4), moved = intArrayOf(3))
        apply(f2)
        assertSame("child un-promoted back into wrapper", wrapper, child.parent)
        val lp2 = child.layoutParams as FrameLayout.LayoutParams
        assertEquals("recomputed local X on un-promotion", 15, lp2.leftMargin)
        assertEquals("recomputed local Y on un-promotion (110 - 90)", 20, lp2.topMargin)
        assertEquals("synchronous scroll content layout applied on same frame", 20, child.top)
    }

    @Test
    fun stickyNodeDoesNotOverrideLaterStep8SiblingViaTranslationZ() {
        // Isolated SC Container(2) -> [Sticky(3, position=sticky), LaterStep8(4, z_index=0)].
        val s = TestScene(capacity = 8, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 0f, 0f, 80f, 40f)
            .node(4, 2, 0f, 0f, 80f, 40f)
        val lt = s.table(Layout.KEY, Layout.WORDS)
        s.set(lt, 3, Layout.POSITION, NvTables.Values.Position.STICKY)
        val vt = s.table(Visual.KEY, Visual.WORDS)
        s.set(vt, 2, Visual.OPACITY, 1f).set(vt, 2, Visual.ISOLATION, NvTables.Values.Isolation.ISOLATE)
        s.set(vt, 4, Visual.OPACITY, 1f).set(vt, 4, Visual.Z_INDEX, 0)
        apply(s)

        val container = view(s, 2) as ViewGroup
        val sticky = view(s, 3)
        val later = view(s, 4)
        assertEquals(0f, sticky.z, 0f)
        assertEquals(0f, later.z, 0f)
        assertTrue("later Step 8 sibling stays above earlier sticky sibling", container.indexOfChild(later) > container.indexOfChild(sticky))
    }

    @Test
    fun stickyBaseLeftFallbackUsesPromotedXWhenNonFrameLayoutParams() {
        val s = TestScene(capacity = 8, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 65f, 0f, 80f, 40f)
            .node(4, 3, 75f, 12f, 50f, 30f) // local x=10 inside wrapper(3), promotedX=75 inside root(1)
        val lt = s.table(Layout.KEY, Layout.WORDS)
        s.set(lt, 4, Layout.POSITION, NvTables.Values.Position.STICKY)
        val vt = s.table(Visual.KEY, Visual.WORDS)
        s.set(vt, 4, Visual.Z_INDEX, 5)
        apply(s)

        val node = renderer.node(s.id(4))!!
        assertEquals(s.id(1), node.stackingHostId)
        assertEquals(75f, node.promotedX, 0.01f)
        assertEquals(10f, node.x, 0.01f)
        // Simulate non-FrameLayout.LayoutParams so NvStickyOffset.baseLeftPx hits its fallback branch.
        node.view.layoutParams = ViewGroup.LayoutParams(50, 30)
        node.view.layout(0, 0, 50, 30)
        val binding = NvStickyOffset.Binding(node.id, null)
        NvStickyOffset().applyStackingOnly(node, binding, 1f)
        assertEquals("fallback baseLeftPx must use promotedX (75), not local x (10)", 75, node.view.left)
        assertEquals(12, node.view.top)
    }

    @Test
    fun rtlScrollOriginShiftUpdateRefreshesPromotedXAndLeftMargin() {
        fun build(frameId: Long, sibX: Float, dirty: IntArray? = null, moved: IntArray? = null): TestScene {
            val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
                .node(2, 1, 0f, 0f, 200f, 120f)
                .node(3, 2, -100f, 0f, 100f, 60f)   // static wrapper
                .node(4, 3, -40f, 10f, 40f, 30f)    // promoted child (z=5)
                .node(5, 2, sibX, 70f, 80f, 40f)    // sibling driving RTL minX
            s.layoutDirection(2, NvRuntimeAbi.LAYOUT_DIR_RTL)
            if (dirty != null) s.dirty = dirty
            if (moved != null) s.moved = moved
            val st = s.table(Scroll.KEY, Scroll.WORDS)
            s.set(st, 2, Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL)
            val vt = s.table(Visual.KEY, Visual.WORDS)
            s.set(vt, 4, Visual.Z_INDEX, 5)
            return s
        }

        val f1 = build(1L, sibX = -100f)
        apply(f1)
        layout(root, 200, 120)
        val scroller = renderer.node(f1.id(2))!!
        val promoted = renderer.node(f1.id(4))!!
        assertSame("child promoted into RTL scroll content", scroller.content, promoted.view.parent)
        assertEquals(100f, scroller.rtlOriginShiftDp, 0.01f)
        assertEquals(60f, promoted.promotedX, 0.01f)
        assertEquals(60, (promoted.view.layoutParams as FrameLayout.LayoutParams).leftMargin)

        // Frame 2: only sibling(5) moves further negative -> rtlOriginShiftDp grows 100 -> 220.
        val f2 = build(2L, sibX = -220f, dirty = IntArray(0), moved = intArrayOf(5))
        apply(f2)
        assertEquals(220f, scroller.rtlOriginShiftDp, 0.01f)
        assertEquals("promotedX updated for new RTL origin shift", 180f, promoted.promotedX, 0.01f)
        assertEquals("leftMargin updated for new RTL origin shift", 180, (promoted.view.layoutParams as FrameLayout.LayoutParams).leftMargin)
        assertEquals("synchronous layout reflects shifted promoted left", 180, promoted.view.left)
    }
}
