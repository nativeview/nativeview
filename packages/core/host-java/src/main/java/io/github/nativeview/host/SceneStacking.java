package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * Shared CSS 2.1 Appendix E / CSS Transforms / CSS Positioned Layout stacking classification and
 * cross-parent {@code z-index} promotion resolution for Java/Kotlin hosts (Android Views, etc.).
 * Mirrors {@code packages/core/host-cxx/include/nv/host/stacking.hpp} and
 * {@code packages/core/layout/src/scene/stacking/style.rs}.
 */
public final class SceneStacking {
    private SceneStacking() {}

    public static final int MAX_WALK_DEPTH = 512;
    public static final Key64 GLASS_TABLE_KEY = Key64.of("nv.glass");

    private static volatile Key64[] registeredScKeys = new Key64[] { GLASS_TABLE_KEY };

    /** Registers a module table key carrying {@code table_flags::STACKING_CONTEXT} so {@link SceneSemantics.Tables#bind} binds its slot once per scene. */
    public static synchronized void registerStackingContextTable(Key64 key) {
        if (key == null) return;
        for (Key64 existing : registeredScKeys) {
            if (existing.equals(key)) return;
        }
        final Key64[] next = java.util.Arrays.copyOf(registeredScKeys, registeredScKeys.length + 1);
        next[registeredScKeys.length] = key;
        registeredScKeys = next;
    }

    static void bindStackingContextTables(SceneReader s, SceneSemantics.Tables t) {
        t.stackingContextMaskLo = 0L;
        t.stackingContextMaskHi = 0L;
        if (s == null) return;
        for (Key64 key : registeredScKeys) {
            final TableReader tr = s.findTable(key);
            if (tr != null) t.markStackingContextSlot(tr.slot());
        }
    }

    /** Returns {@code true} when compositor animation channel {@code property} animates a CSS transform. */
    public static boolean compositorAnimIsTransform(int property) {
        return property == NvRuntimeAbi.COMP_ANIM_PROP_TRANSLATE_X
                || property == NvRuntimeAbi.COMP_ANIM_PROP_TRANSLATE_Y
                || property == NvRuntimeAbi.COMP_ANIM_PROP_SCALE_X
                || property == NvRuntimeAbi.COMP_ANIM_PROP_SCALE_Y
                || property == NvRuntimeAbi.COMP_ANIM_PROP_ROTATE_DEG;
    }

    /** Returns {@code true} when compositor animation channel {@code property} creates a stacking context. */
    public static boolean compositorAnimCreatesSc(int property) {
        return compositorAnimIsTransform(property) || property == NvRuntimeAbi.COMP_ANIM_PROP_OPACITY;
    }

    /** Returns {@code true} when {@code index} is a Flex/InlineFlex/Grid container (whose items obey {@code order} and {@code z-index}). */
    public static boolean isOrderedLayoutContainer(SceneReader s, SceneSemantics.Tables t, int index) {
        if (s == null || index <= 0 || !s.isLive(index)) return false;
        final int lr = t != null && t.layout != null ? s.rowOf(t.layout, index) : -1;
        final int d = lr >= 0 ? t.layout.u32(lr, NvTables.Layout.DISPLAY) : NvTables.Values.Display.FLEX;
        return d == NvTables.Values.Display.FLEX
                || d == NvTables.Values.Display.INLINE_FLEX
                || d == NvTables.Values.Display.GRID;
    }

    public static final int ANCESTOR_PASS_THROUGH = 0;
    public static final int ANCESTOR_STOP_AT_HOST = 1;
    public static final int ANCESTOR_ABORT = 2;

    /** Callback classifying an ancestor as pass-through, valid hostable stop, or unhostable abort. */
    @FunctionalInterface
    public interface AncestorPolicy {
        int classifyAncestor(int ancestorIndex);
    }

    /** Mutable reusable classification result (zero per-call allocation). */
    public static final class Info {
        public boolean createsSc;
        public boolean isPositioned;
        public boolean hasExplicitZ;
        public int effectiveZ;
        public boolean clipsOrScrolls;
        public boolean hasTransform;

        public void reset() {
            createsSc = false;
            isPositioned = false;
            hasExplicitZ = false;
            effectiveZ = 0;
            clipsOrScrolls = false;
            hasTransform = false;
        }

        /** True for CSS 2.1 Appendix E Step 8 boxes: positioned or SC boxes with {@code effectiveZ == 0}. */
        public boolean isStep8() {
            return effectiveZ == 0 && (isPositioned || createsSc);
        }

        /** CSS 2.1 Appendix E paint rank: {@code z < 0} < static (0) < Step 8 (1) < {@code z > 0}. */
        public long paintRank() {
            if (effectiveZ != 0) return ((long) effectiveZ) * 2L;
            return isStep8() ? 1L : 0L;
        }
    }

    /** Returns the CSS Flexbox/Grid {@code order} of {@code index} (defaults to {@code 0}). */
    public static int layoutOrder(SceneReader s, SceneSemantics.Tables t, int index) {
        if (s == null || t == null || t.layout == null || index <= 0 || !s.isLive(index)) return 0;
        final int lr = s.rowOf(t.layout, index);
        return lr >= 0 ? t.layout.i32(lr, NvTables.Layout.ORDER) : 0;
    }

    /** Returns effective CSS {@code z-index} of {@code index}, honoring {@code z_applies} (0 when ignored/auto). */
    public static int effectiveZ(SceneReader s, SceneSemantics.Tables t, int index) {
        if (s == null || t == null || t.visual == null || index <= 0 || !s.isLive(index)) return 0;
        final int vr = s.rowOf(t.visual, index);
        if (vr < 0 || !t.visual.isPresent(vr, NvTables.Visual.Z_INDEX)) return 0;
        final boolean isRoot = index == SceneSemantics.ROOT_INDEX;
        final boolean isTopLayer = SceneSemantics.isHoisted(s, index);
        final int lr = t.layout != null ? s.rowOf(t.layout, index) : -1;
        final int pos = lr >= 0 ? t.layout.u32(lr, NvTables.Layout.POSITION) : NvTables.Values.Position.STATIC;
        if (pos != NvTables.Values.Position.STATIC) return t.visual.i32(vr, NvTables.Visual.Z_INDEX);
        if (isRoot || isTopLayer) return 0;
        final int pIdx = SceneSemantics.boxParentIndex(s, index);
        if (pIdx <= 0) return 0;
        final int plr = t.layout != null ? s.rowOf(t.layout, pIdx) : -1;
        final int parentDisplay = plr >= 0
                ? t.layout.u32(plr, NvTables.Layout.DISPLAY)
                : NvTables.Values.Display.FLEX;
        final boolean parentFlexOrGrid = parentDisplay == NvTables.Values.Display.FLEX
                || parentDisplay == NvTables.Values.Display.INLINE_FLEX
                || parentDisplay == NvTables.Values.Display.GRID;
        return parentFlexOrGrid ? t.visual.i32(vr, NvTables.Visual.Z_INDEX) : 0;
    }

    private static boolean isTranslucentOpacity(float opacity) {
        return Float.isFinite(opacity) && opacity < (1f - 1e-4f);
    }

    private static boolean overflowClips(int overflow) {
        return overflow != NvTables.Values.Overflow.VISIBLE;
    }

    private static boolean hasStackingContextTable(SceneReader s, SceneSemantics.Tables t, int index) {
        if (t == null || (t.stackingContextMaskLo == 0L && t.stackingContextMaskHi == 0L)) return false;
        return ((s.tableSetLo(index) & t.stackingContextMaskLo) | (s.tableSetHi(index) & t.stackingContextMaskHi)) != 0L;
    }

    /** Classifies stacking-context creation, effective CSS {@code z-index}, and clip/scroll containment. */
    public static void classify(
            SceneReader s, SceneSemantics.Tables t, int index, Transform2D tfScratch, Info out) {
        out.reset();
        if (s == null || index <= 0 || !s.isLive(index)) return;
        final int nid = s.nodeId(index);
        final boolean isRoot = index == SceneSemantics.ROOT_INDEX;
        final boolean isTopLayer = SceneSemantics.isHoisted(s, index);

        final int lr = t != null && t.layout != null ? s.rowOf(t.layout, index) : -1;
        final int vr = t != null && t.visual != null ? s.rowOf(t.visual, index) : -1;
        final int sr = t != null && t.scroll != null ? s.rowOf(t.scroll, index) : -1;

        final int pos = lr >= 0 ? t.layout.u32(lr, NvTables.Layout.POSITION) : NvTables.Values.Position.STATIC;
        int parentDisplay = NvTables.Values.Display.BLOCK;
        if (!isRoot && !isTopLayer) {
            final int pIdx = SceneSemantics.boxParentIndex(s, index);
            if (pIdx > 0) {
                final int plr = t != null && t.layout != null ? s.rowOf(t.layout, pIdx) : -1;
                parentDisplay = plr >= 0
                        ? t.layout.u32(plr, NvTables.Layout.DISPLAY)
                        : NvTables.Values.Display.FLEX;
            }
        }

        final boolean isPositioned = pos != NvTables.Values.Position.STATIC;
        out.isPositioned = isPositioned;
        final boolean parentFlexOrGrid = parentDisplay == NvTables.Values.Display.FLEX
                || parentDisplay == NvTables.Values.Display.INLINE_FLEX
                || parentDisplay == NvTables.Values.Display.GRID;
        final boolean zApplies = isPositioned || parentFlexOrGrid;
        if (zApplies && vr >= 0 && t.visual.isPresent(vr, NvTables.Visual.Z_INDEX)) {
            out.hasExplicitZ = true;
            out.effectiveZ = t.visual.i32(vr, NvTables.Visual.Z_INDEX);
        }

        final float opacity = vr >= 0 ? t.visual.f32Or(vr, NvTables.Visual.OPACITY, 1f) : 1f;
        final int isolation = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.ISOLATION) : NvTables.Values.Isolation.AUTO;
        final int blend = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.MIX_BLEND_MODE) : NvTables.Values.BlendMode.NORMAL;
        final int clipPath = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.CLIP_PATH) : 0;
        final int filter = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.FILTER) : 0;
        final int backdropFilter = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.BACKDROP_FILTER) : 0;
        final int maskImage = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.MASK_IMAGE) : 0;
        final int ovX = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.OVERFLOW_X) : NvTables.Values.Overflow.VISIBLE;
        final int ovY = vr >= 0 ? t.visual.u32(vr, NvTables.Visual.OVERFLOW_Y) : NvTables.Values.Overflow.VISIBLE;

        boolean animTransform = false, animOpacity = false;
        if (t != null && t.compositorAnimCount > 0) {
            for (int i = 0; i < t.compositorAnimCount; i++) {
                if (t.compositorAnimNodeIds[i] != nid) continue;
                final int prop = t.compositorAnimProps[i] & 0xFF;
                if (compositorAnimIsTransform(prop)) animTransform = true;
                else if (prop == NvRuntimeAbi.COMP_ANIM_PROP_OPACITY) animOpacity = true;
            }
        }

        if (t != null && t.transform != null) tfScratch.read(s, t.transform, index);
        else tfScratch.clear();
        out.hasTransform = animTransform || tfScratch.hasTransformOps() || tfScratch.hasPerspective()
                || tfScratch.isPreserve3D() || tfScratch.isBackfaceHidden();

        out.createsSc = isRoot || isTopLayer || out.hasExplicitZ
                || pos == NvTables.Values.Position.FIXED || pos == NvTables.Values.Position.STICKY
                || isTranslucentOpacity(opacity) || animOpacity || out.hasTransform
                || isolation == NvTables.Values.Isolation.ISOLATE
                || blend != NvTables.Values.BlendMode.NORMAL
                || clipPath != 0 || filter != 0 || backdropFilter != 0 || maskImage != 0
                || hasStackingContextTable(s, t, index);

        out.clipsOrScrolls = sr >= 0 || overflowClips(ovX) || overflowClips(ovY)
                || clipPath != 0 || maskImage != 0;
    }

    /**
     * Resolves the packed {@code NodeId} of the stacking host container that {@code index} should
     * be promoted into when it has non-zero CSS {@code paintRank()} inside non-barrier ancestors:
     * {@code effectiveZ != 0} walks past non-SC/non-clip/non-scroll ancestors; Step 8 also stops at
     * positioned ancestors. Returns {@code 0} when {@code index} stays in its normal layout parent.
     */
    public static int resolveStackingHostParent(
            SceneReader s,
            SceneSemantics.Tables t,
            int index,
            AncestorPolicy ancestorPolicy,
            Transform2D tfScratch,
            Info infoScratch) {
        if (s == null || index <= SceneSemantics.ROOT_INDEX || !s.isLive(index)) return 0;
        if (SceneSemantics.isHoisted(s, index)) return 0;
        classify(s, t, index, tfScratch, infoScratch);
        if (infoScratch.paintRank() == 0L) return 0;
        final boolean step8 = infoScratch.isStep8();

        final int imm = SceneSemantics.boxParentIndex(s, index);
        if (imm <= SceneSemantics.ROOT_INDEX) return 0;

        int cur = imm;
        for (int step = 0; step < MAX_WALK_DEPTH && cur > 0; step++) {
            if (cur == SceneSemantics.ROOT_INDEX) return s.nodeId(SceneSemantics.ROOT_INDEX);
            final int pol = ancestorPolicy != null ? ancestorPolicy.classifyAncestor(cur) : ANCESTOR_PASS_THROUGH;
            if (pol == ANCESTOR_ABORT) return 0;
            classify(s, t, cur, tfScratch, infoScratch);
            if (pol == ANCESTOR_STOP_AT_HOST || infoScratch.createsSc || infoScratch.clipsOrScrolls
                    || (step8 && infoScratch.isPositioned)) {
                return cur == imm ? 0 : s.nodeId(cur);
            }
            final int next = SceneSemantics.boxParentIndex(s, cur);
            if (next <= 0 || next == cur) return cur == imm ? 0 : s.nodeId(cur);
            cur = next;
        }
        return 0;
    }

    /** Compares two live nodes in document DFS pre-order ({@code < 0} if {@code aId} precedes {@code bId}). */
    public static int compareSceneTreeOrder(SceneReader s, int aId, int bId, int[] pa, int[] pb) {
        if (aId == bId) return 0;
        final int la = collectAncestors(s, aId, pa);
        final int lb = collectAncestors(s, bId, pb);
        int ia = la, ib = lb;
        while (ia > 0 && ib > 0 && pa[ia - 1] == pb[ib - 1]) {
            ia--;
            ib--;
        }
        if (ia == 0) return -1;
        if (ib == 0) return 1;
        if (ia < la && ib < lb && pa[ia] == pb[ib]) {
            final int lcaIdx = s.resolve(pa[ia]);
            final int childA = pa[ia - 1], childB = pb[ib - 1];
            if (lcaIdx > 0) {
                for (int k = 0, n = s.childCount(lcaIdx); k < n; k++) {
                    final int cid = s.childId(lcaIdx, k);
                    if (cid == childA) return -1;
                    if (cid == childB) return 1;
                }
            }
        }
        return Integer.compareUnsigned(aId, bId);
    }

    /**
     * Compares two live nodes in CSS paint tree order, honoring Flexbox/Grid {@code order} at
     * flex/grid box-LCAs (including flattened {@code display: contents} items) before DOM order.
     */
    public static int compareSceneTreeOrder(
            SceneReader s, SceneSemantics.Tables t, int aId, int bId, int[] pa, int[] pb) {
        if (aId == bId) return 0;
        if (t == null) return compareSceneTreeOrder(s, aId, bId, pa, pb);
        final int ra = collectBoxAncestors(s, aId, pa);
        final int rb = collectBoxAncestors(s, bId, pb);
        final boolean skippedContents = ((ra | rb) & Integer.MIN_VALUE) != 0;
        final int la = ra & Integer.MAX_VALUE, lb = rb & Integer.MAX_VALUE;
        int ia = la, ib = lb;
        while (ia > 0 && ib > 0 && pa[ia - 1] == pb[ib - 1]) {
            ia--;
            ib--;
        }
        if (ia == 0) return -1;
        if (ib == 0) return 1;
        if (ia < la && ib < lb && pa[ia] == pb[ib]) {
            final int lcaIdx = s.resolve(pa[ia]);
            final int childA = pa[ia - 1], childB = pb[ib - 1];
            if (lcaIdx > 0) {
                if (isOrderedLayoutContainer(s, t, lcaIdx)) {
                    final int oa = layoutOrder(s, t, s.resolve(childA));
                    final int ob = layoutOrder(s, t, s.resolve(childB));
                    if (oa != ob) return Integer.compare(oa, ob);
                }
                if (!skippedContents) {
                    for (int k = 0, n = s.childCount(lcaIdx); k < n; k++) {
                        final int cid = s.childId(lcaIdx, k);
                        if (cid == childA) return -1;
                        if (cid == childB) return 1;
                    }
                }
            }
        }
        return compareSceneTreeOrder(s, aId, bId, pa, pb);
    }

    /** Returns count in low 31 bits; bit 31 ({@link Integer#MIN_VALUE}) set if any {@code display: contents}/inline wrapper was skipped. */
    private static int collectBoxAncestors(SceneReader s, int id, int[] out) {
        int len = 0;
        int skipped = 0;
        int cur = id;
        while (cur != 0 && len < out.length) {
            out[len++] = cur;
            final int idx = s.resolve(cur);
            if (idx <= SceneSemantics.ROOT_INDEX) break;
            final int rawParent = s.parent(idx);
            final int pIdx = SceneSemantics.boxParentIndex(s, idx);
            if (pIdx <= 0) break;
            final int p = s.nodeId(pIdx);
            if (p != rawParent) skipped = Integer.MIN_VALUE;
            if (p == 0 || p == cur) break;
            cur = p;
        }
        return len | skipped;
    }

    private static int collectAncestors(SceneReader s, int id, int[] out) {
        int len = 0;
        int cur = id;
        while (cur != 0 && len < out.length) {
            out[len++] = cur;
            final int idx = s.resolve(cur);
            if (idx <= SceneSemantics.ROOT_INDEX) break;
            final int p = s.parent(idx);
            if (p == 0 || p == cur) break;
            cur = p;
        }
        return len;
    }
}
