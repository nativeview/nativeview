package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

final class SceneStackingTest {
    private SceneStackingTest() {}

    static void run(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(24, 1L, 1);
        final PackedTable layout = b.table(NvTables.Layout.KEY, 0, NvTables.Layout.WORDS, true)
                .withDefaults(NvTables.Layout.defaults());
        final PackedTable visual = b.table(NvTables.Visual.KEY, 1, NvTables.Visual.WORDS, true)
                .withDefaults(NvTables.Visual.defaults());
        final PackedTable scroll = b.table(NvTables.Scroll.KEY, 2, NvTables.Scroll.WORDS, true)
                .withDefaults(NvTables.Scroll.defaults());
        final PackedTable transform = b.table(NvTables.Transform.KEY, 3, NvTables.Transform.WORDS, true)
                .withDefaults(NvTables.Transform.defaults());
        final PackedTable glass = b.table(SceneStacking.GLASS_TABLE_KEY, 4, 1, false);
        final Key64 customScKey = Key64.of("nv.test.custom_sc_java");
        SceneStacking.registerStackingContextTable(customScKey);
        final PackedTable customSc = b.table(customScKey, 5, 1, false);

        // 1: Root (block)
        b.rect(1, 0f, 0f, 400f, 400f);
        layout.set(1, NvTables.Layout.DISPLAY, NvTables.Values.Display.BLOCK);

        // 2: border_shape != 0 with overflow: visible -> 3 (relative, z=5) MUST promote to Root!
        b.node(2, 1, 0f, 0f, 100f, 50f);
        visual.set(2, NvTables.Visual.BORDER_SHAPE, 77);
        b.node(3, 2, 10f, 10f, 50f, 30f);
        layout.set(3, NvTables.Layout.POSITION, NvTables.Values.Position.RELATIVE);
        visual.set(3, NvTables.Visual.Z_INDEX, 5);

        // 4: nv.glass (SC) -> 5 (static wrap) -> 6 (relative, z=3) stops at 4 (`StopAtHost`).
        b.node(4, 1, 0f, 60f, 100f, 50f);
        glass.row(4);
        b.node(5, 4, 0f, 60f, 80f, 40f);
        b.node(6, 5, 10f, 65f, 40f, 20f);
        layout.set(6, NvTables.Layout.POSITION, NvTables.Values.Position.RELATIVE);
        visual.set(6, NvTables.Visual.Z_INDEX, 3);

        // 7: custom registered SC module table -> 8 (relative, z=2) trapped at 7.
        b.node(7, 1, 0f, 120f, 100f, 50f);
        customSc.row(7);
        b.node(8, 7, 10f, 125f, 40f, 20f);
        layout.set(8, NvTables.Layout.POSITION, NvTables.Values.Position.RELATIVE);
        visual.set(8, NvTables.Visual.Z_INDEX, 2);

        // 9: Flex container with negative order, equal order under display: contents, ancestor vs descendant.
        b.node(9, 1, 0f, 180f, 200f, 60f);
        layout.set(9, NvTables.Layout.DISPLAY, NvTables.Values.Display.FLEX);
        b.node(10, 9, 0f, 0f, 0f, 0f).boxKind(10, NvRuntimeAbi.BOX_KIND_CONTENTS);
        b.node(11, 10, 0f, 180f, 40f, 40f);
        layout.set(11, NvTables.Layout.ORDER, -1);
        b.node(12, 9, 0f, 0f, 0f, 0f).boxKind(12, NvRuntimeAbi.BOX_KIND_CONTENTS);
        b.node(13, 12, 40f, 180f, 40f, 40f);
        layout.set(13, NvTables.Layout.ORDER, -1);
        b.node(14, 9, 80f, 180f, 40f, 40f);
        layout.set(14, NvTables.Layout.ORDER, -5);
        b.node(15, 14, 80f, 180f, 20f, 20f);

        // 16: Static wrapper -> 17 (opacity anim), 18 (translateX anim), 19 (background anim).
        b.node(16, 1, 0f, 250f, 200f, 50f);
        layout.set(16, NvTables.Layout.DISPLAY, NvTables.Values.Display.BLOCK);
        b.node(17, 16, 0f, 250f, 40f, 40f);
        b.node(18, 16, 40f, 250f, 40f, 40f);
        b.node(19, 16, 80f, 250f, 40f, 40f);

        // 20 (generation 1) vs 21 (generation 200 -> negative signed int!) for unsigned tie-break.
        b.node(20, 1, 0f, 310f, 20f, 20f).generation(20, 1);
        b.node(21, 1, 20f, 310f, 20f, 20f).generation(21, 200);
        // 22: Static inside block with z_index=9 (ignored) vs 23: scroll container.
        b.node(22, 16, 120f, 250f, 40f, 40f);
        visual.set(22, NvTables.Visual.Z_INDEX, 9);
        b.node(23, 1, 0f, 340f, 100f, 50f);
        scroll.set(23, NvTables.Scroll.AXES, NvTables.Values.ScrollAxes.VERTICAL);

        final SceneReader s = new SceneReader().attach(b.header(), b.slabs());
        final SceneSemantics.Tables t = new SceneSemantics.Tables().bind(s);
        t.addCompositorAnimation(s.nodeId(17), NvRuntimeAbi.COMP_ANIM_PROP_OPACITY);
        t.addCompositorAnimation(s.nodeId(18), NvRuntimeAbi.COMP_ANIM_PROP_TRANSLATE_X);
        t.addCompositorAnimation(s.nodeId(19), NvRuntimeAbi.COMP_ANIM_PROP_BACKGROUND);

        final Transform2D tf = new Transform2D();
        final SceneStacking.Info info = new SceneStacking.Info();
        final int[] pa = new int[SceneStacking.MAX_WALK_DEPTH];
        final int[] pb = new int[SceneStacking.MAX_WALK_DEPTH];

        // 1. Null-tables guard (Low #13).
        SceneStacking.classify(s, null, 2, tf, info);
        c.that(!info.createsSc && !info.clipsOrScrolls && info.paintRank() == 0L, "classify handles null tables");

        // 2. border_shape != 0 + overflow: visible does NOT clip or trap promoted child (High #6).
        SceneStacking.classify(s, t, 2, tf, info);
        c.that(!info.clipsOrScrolls && !info.createsSc, "border_shape with overflow:visible does not clip");
        c.eq(SceneStacking.resolveStackingHostParent(s, t, 3, null, tf, info), s.nodeId(1),
                "child inside border_shape wrapper promotes to root");

        // 3. nv.glass (`StopAtHost`) and custom registered SC table (High #7, Medium #10).
        SceneStacking.classify(s, t, 4, tf, info);
        c.that(info.createsSc, "nv.glass creates SC via bound mask");
        c.eq(SceneStacking.resolveStackingHostParent(s, t, 6,
                anc -> anc == 4 ? SceneStacking.ANCESTOR_STOP_AT_HOST : SceneStacking.ANCESTOR_PASS_THROUGH, tf, info),
                s.nodeId(4), "grandchild promotes into nv.glass host");
        SceneStacking.classify(s, t, 7, tf, info);
        c.that(info.createsSc, "custom SC table creates SC via bound mask");
        c.eq(SceneStacking.resolveStackingHostParent(s, t, 8, null, tf, info), 0, "direct child of custom SC stays put");

        // 4. Active compositor animations (Medium #12).
        SceneStacking.classify(s, t, 17, tf, info);
        c.that(info.createsSc && !info.hasTransform && info.isStep8() && info.paintRank() == 1L,
                "opacity compositor animation creates Step 8 SC");
        c.eq(SceneStacking.resolveStackingHostParent(s, t, 17, null, tf, info), s.nodeId(1),
                "opacity compositor animation promotes across static wrapper");
        SceneStacking.classify(s, t, 18, tf, info);
        c.that(info.createsSc && info.hasTransform && info.isStep8() && info.paintRank() == 1L,
                "transform compositor animation creates Step 8 SC");
        SceneStacking.classify(s, t, 19, tf, info);
        c.that(!info.createsSc && !info.hasTransform && info.paintRank() == 0L,
                "background compositor animation does not create SC");

        // 5. Block ignores static z-index; scroll clips.
        SceneStacking.classify(s, t, 22, tf, info);
        c.that(!info.hasExplicitZ && info.effectiveZ == 0 && info.paintRank() == 0L, "block ignores static z-index");
        SceneStacking.classify(s, t, 23, tf, info);
        c.that(info.clipsOrScrolls, "scroll container sets clipsOrScrolls");

        // 6. compareSceneTreeOrder: negative order, equal order under display: contents, ancestor vs descendant, unsigned tie-break.
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(14), s.nodeId(11), pa, pb) < 0,
                "negative order -5 precedes -1");
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(15), s.nodeId(11), pa, pb) < 0,
                "descendant of order -5 precedes order -1");
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(11), s.nodeId(13), pa, pb) < 0,
                "equal order under display:contents falls back to DOM order");
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(14), s.nodeId(15), pa, pb) < 0,
                "ancestor precedes descendant under flex order");
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(15), s.nodeId(14), pa, pb) > 0,
                "descendant follows ancestor under flex order");
        c.that(SceneStacking.compareSceneTreeOrder(s, t, s.nodeId(20), s.nodeId(21), pa, pb) < 0,
                "fast path DOM sibling order works without display:contents");
        // Unsigned fallback when comparing detached/invalid ids with MSB set (`0xC8000015` > `0x01000014`).
        c.that(SceneStacking.compareSceneTreeOrder(s, 0x01000014, 0xC8000015, pa, pb) < 0,
                "unsigned nodeId fallback tie-breaker");
    }
}
