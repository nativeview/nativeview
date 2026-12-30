package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.host.generated.ScrollSnapVectors;

/**
 * Where scrolling comes to rest: the solver, and the whole of it over the generated vectors of the Rust
 * reference ([INV:scroll-snap-conformance]).
 */
final class ScrollSnapTest {
    private ScrollSnapTest() {}

    static void run(Check c) {
        for (ScrollSnapVectors.Vector v : ScrollSnapVectors.all()) answersAsTheReference(c, v);
        solver(c);
        pagesRightToLeft(c);
        withoutASnapAxis(c);
        growsWithItsItems(c);
    }

    private static SceneReader scene(ScrollSnapVectors.Vector v) {
        final PackedSceneBuilder b = new PackedSceneBuilder(v.nodes.length + 1, 1L, 0);
        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true).withDefaults(NvTables.Layout.defaults());
        final PackedTable visual = b.table(NvTables.Visual.KEY, 1, NvTables.Visual.WORDS, true).withDefaults(NvTables.Visual.defaults());
        final PackedTable scroll = b.table(NvTables.Scroll.KEY, 2, NvTables.Scroll.WORDS, false).withDefaults(NvTables.Scroll.defaults());
        for (int slot = 1; slot <= v.nodes.length; slot++) {
            final ScrollSnapVectors.Node n = v.nodes[slot - 1];
            if (slot == 1) b.rect(slot, n.x, n.y, n.width, n.height);
            else b.node(slot, n.parent, n.x, n.y, n.width, n.height);
            b.boxKind(slot, n.boxKind);
            if (n.isTopLayer) b.overlay(slot, n.x, n.y, n.width, n.height, 0, 1);
            if (v.isRtl) b.layoutDirection(slot, NvRuntimeAbi.LAYOUT_DIR_RTL);
            layout.set(slot, NvTables.Layout.POSITION, n.position)
                    .set(slot, NvTables.Layout.SCROLL_SNAP_ALIGN, n.align)
                    .set(slot, NvTables.Layout.SCROLL_SNAP_STOP, n.stop);
            visual.set(slot, NvTables.Visual.OVERFLOW_X, n.overflow).set(slot, NvTables.Visual.OVERFLOW_Y, n.overflow);
            if (n.axes >= 0) scroll.set(slot, NvTables.Scroll.AXES, n.axes);
        }
        scroll.set(v.container, NvTables.Scroll.SCROLL_SNAP_AXIS, v.axis)
                .set(v.container, NvTables.Scroll.SCROLL_SNAP_STRICTNESS, v.strictness)
                .set(v.container, NvTables.Scroll.SCROLL_PADDING_TOP, v.padding[0])
                .set(v.container, NvTables.Scroll.SCROLL_PADDING_RIGHT, v.padding[1])
                .set(v.container, NvTables.Scroll.SCROLL_PADDING_BOTTOM, v.padding[2])
                .set(v.container, NvTables.Scroll.SCROLL_PADDING_LEFT, v.padding[3]);
        return b.attach(new SceneReader());
    }

    private static void answersAsTheReference(Check c, ScrollSnapVectors.Vector v) {
        final SceneReader s = scene(v);
        final ScrollSnap.Config config = ScrollSnap.of(s, s.nodeId(v.container));
        if (config == null) {
            c.that(false, v.name + ": has a snap axis");
            return;
        }
        final ScrollSnapVectors.Node port = v.nodes[v.container - 1];
        c.eq(config.itemCount(), v.items.length, v.name + ": how many items");
        for (int i = 0; i < Math.min(config.itemCount(), v.items.length); i++) {
            final ScrollSnapVectors.Node n = v.nodes[v.items[i] - 1];
            c.that(near(config.start(i, true), n.x - port.x) && near(config.start(i, false), n.y - port.y)
                    && near(config.extent(i, true), n.width) && near(config.extent(i, false), n.height),
                    v.name + ": box of item " + i);
        }
        final int axes = v.nodes[v.container - 1].axes;
        for (ScrollSnapVectors.Fling f : v.flings) {
            final boolean h = f.isHorizontal;
            final float velocity = f.projected - f.current;
            final ScrollSnap.Result rest = ScrollSnap.resolve2D(
                    config, axes, false,
                    h ? f.current : 0f, h ? 0f : f.current, h ? f.projected : 0f, h ? 0f : f.projected,
                    h ? velocity : 0f, h ? 0f : velocity,
                    port.width, port.height, v.contentWidth, v.contentHeight, false);
            final float offset = h ? rest.x : rest.y;
            final String what = v.name + ": " + f.current + " -> " + f.projected;
            c.that(near(offset, f.offset), what + " rests at " + f.offset + ", not " + offset);
            c.eq(rest.itemIndexPlusOne - 1, f.item, what + " is on item");
        }
    }

    private static boolean near(float a, float b) {
        return Math.abs(a - b) < 0.01f;
    }

    private static ScrollSnap.Config cards(int strictness) {
        final int center = NvTables.Values.ScrollSnapAlign.CENTER;
        final int normal = NvTables.Values.ScrollSnapStop.NORMAL;
        return new ScrollSnap.Config(NvTables.Values.ScrollSnapAxis.X, strictness, 0f, 0f, 0f, 0f, false)
                .item(0f, 0f, 200f, 100f, center, normal)
                .item(220f, 0f, 200f, 100f, center, NvTables.Values.ScrollSnapStop.ALWAYS)
                .item(440f, 0f, 200f, 100f, center, normal)
                .item(660f, 0f, 200f, 100f, center, normal);
    }

    private static void solver(Check c) {
        final ScrollSnap.AxisResult always = ScrollSnap.resolveAxis(
                cards(NvTables.Values.ScrollSnapStrictness.MANDATORY), true, 0f, 560f, 1200f, 300f, 0f, 560f, false);
        c.that(always != null && always.itemIndex == 1 && near(always.offset, 170f), "Always stops at card 1");
        final ScrollSnap.Config near = cards(NvTables.Values.ScrollSnapStrictness.PROXIMITY);
        c.that(ScrollSnap.resolveAxis(near, true, 280f, 280f, 0f, 300f, 0f, 560f, false) == null, "Proximity misses the midpoint");
        c.that(ScrollSnap.resolveAxis(near, true, 280f, 280f, 0f, 300f, 0f, 560f, true) != null, "... unless it has to answer");
        final float rtl = ScrollSnap.itemSnapOffset(200f, 100f, NvTables.Values.ScrollSnapAlign.START, 300f, 0f, 500f, 0f, 20f, true);
        c.that(near(rtl, 20f), "RTL Start aligns the end of the item with the end of the port");
    }

    /** Paging keeps the negative offsets of a right-to-left container: {@code [-400, 0]} settles at -200, not 0. */
    private static void pagesRightToLeft(Check c) {
        final ScrollSnap.Result page = ScrollSnap.resolve2D(
                null, NvTables.Values.ScrollAxes.HORIZONTAL, true,
                -120f, 0f, -180f, 0f, -60f, 0f, 200f, 100f, 600f, 100f, false, true);
        c.that(page.snappedX && near(page.x, -200f) && page.itemIndexPlusOne == 0, "RTL paging");
    }

    private static void withoutASnapAxis(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(5, 1L, 0)
                .node(2, 1, 0f, 0f, 300f, 100f).node(3, 2, 0f, 0f, 300f, 100f);
        b.table(NvTables.Scroll.KEY, 2, NvTables.Scroll.WORDS, false).withDefaults(NvTables.Scroll.defaults())
                .set(2, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.HORIZONTAL);
        final SceneReader s = b.attach(new SceneReader());
        c.that(ScrollSnap.of(s, s.nodeId(2)) == null, "no snap axis: nothing to read");
        c.that(ScrollSnap.of(s, s.nodeId(3)) == null, "no Scroll row: nothing to read");
        c.that(ScrollSnap.of(s, 4) == null, "a node that is gone: nothing to read");
    }

    private static void growsWithItsItems(Check c) {
        final ScrollSnap.Config many = new ScrollSnap.Config(
                NvTables.Values.ScrollSnapAxis.X, NvTables.Values.ScrollSnapStrictness.MANDATORY, 0f, 0f, 0f, 0f, false);
        for (int i = 0; i < 100; i++) {
            many.item(i * 300f, 0f, 300f, 100f, NvTables.Values.ScrollSnapAlign.START, NvTables.Values.ScrollSnapStop.NORMAL);
        }
        final ScrollSnap.AxisResult far = ScrollSnap.resolveAxis(many, true, 0f, 26_390f, 0f, 300f, 0f, 29_700f, false);
        c.that(far != null && far.itemIndex == 88 && near(far.offset, 26_400f), "item 88 of 100");
    }
}
