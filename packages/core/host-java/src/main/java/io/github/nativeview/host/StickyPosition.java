package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * Single-source zero-allocation CSS {@code position: sticky} solver for JVM/Android hosts
 * (shared by Android Views and Jetpack Compose), matching Rust {@code compute_sticky_offset_directed}.
 */
public final class StickyPosition {
    private StickyPosition() {}

    /** Layout-frame normal-flow sticky constraint; evaluate on every scroll pixel with zero allocations. */
    public static final class Constraint {
        public final int scrollerId;
        public final int parentStickyId;
        public final int stickyDepth;
        public final float itemX, itemY, itemW, itemH;
        public final float cbX, cbY, cbW, cbH;
        public final float vpX, vpY, vpW, vpH;
        public final float top, right, bottom, left;
        public final boolean isRtl;

        public Constraint(int scrollerId, float itemX, float itemY, float itemW, float itemH,
                          float cbX, float cbY, float cbW, float cbH,
                          float vpX, float vpY, float vpW, float vpH,
                          float top, float right, float bottom, float left, boolean isRtl) {
            this(scrollerId, 0, 0, itemX, itemY, itemW, itemH, cbX, cbY, cbW, cbH,
                    vpX, vpY, vpW, vpH, top, right, bottom, left, isRtl);
        }

        public Constraint(int scrollerId, int parentStickyId, int stickyDepth,
                          float itemX, float itemY, float itemW, float itemH,
                          float cbX, float cbY, float cbW, float cbH,
                          float vpX, float vpY, float vpW, float vpH,
                          float top, float right, float bottom, float left, boolean isRtl) {
            this.scrollerId = scrollerId;
            this.parentStickyId = parentStickyId;
            this.stickyDepth = stickyDepth;
            this.itemX = itemX; this.itemY = itemY; this.itemW = itemW; this.itemH = itemH;
            this.cbX = cbX; this.cbY = cbY; this.cbW = cbW; this.cbH = cbH;
            this.vpX = vpX; this.vpY = vpY; this.vpW = vpW; this.vpH = vpH;
            this.top = top; this.right = right; this.bottom = bottom; this.left = left;
            this.isRtl = isRtl;
        }
    }

    /** Mirrors {@code nativeview_tables::layout_ext::clamp_sticky_axis} bit-for-bit (CSS Position 3 §3.5). */
    public static float clampAxis(float itemPos, float itemSize, float cbPos, float cbSize,
                                  float vpPos, float vpSize, float scroll,
                                  float minInset, float maxInset, boolean startWins) {
        final boolean hasMin = Float.isFinite(minInset);
        final boolean hasMax = Float.isFinite(maxInset);
        if (!hasMin && !hasMax) return 0f;
        final float ip = Float.isFinite(itemPos) ? itemPos : 0f;
        final float isz = Float.isFinite(itemSize) && itemSize > 0f ? itemSize : 0f;
        final float cp = Float.isFinite(cbPos) ? cbPos : 0f;
        final float csz = Float.isFinite(cbSize) && cbSize > 0f ? cbSize : 0f;
        final float vp = Float.isFinite(vpPos) ? vpPos : 0f;
        final float vsz = Float.isFinite(vpSize) && vpSize > 0f ? vpSize : 0f;
        final float sc = Float.isFinite(scroll) ? scroll : 0f;

        final float cbMin = cp;
        final float cbMax = Math.max(cp + csz - isz, cbMin);
        final float minDelta = Math.min(cbMin - ip, 0f);
        final float maxDelta = Math.max(cbMax - ip, 0f);
        final float visStart = vp + sc;
        final float visEnd = vp + vsz + sc;

        float effMin = minInset;
        float effMax = maxInset;
        final float minR = hasMin ? effMin : 0f;
        final float maxR = hasMax ? effMax : 0f;
        if (vsz - minR - maxR < isz) {
            if (startWins) {
                if (hasMin && hasMax) return Math.max(minDelta, Math.min(maxDelta, (visStart + minR) - ip));
                if (hasMax) effMax = vsz - minR - isz;
            } else {
                if (hasMin && hasMax) return Math.max(minDelta, Math.min(maxDelta, (visEnd - maxR - isz) - ip));
                if (hasMin) effMin = vsz - maxR - isz;
            }
        }

        float delta = 0f;
        if (hasMax) {
            final float want = (visEnd - effMax - isz) - ip;
            if (delta > want) delta = Math.max(want, minDelta);
        }
        if (hasMin) {
            final float want = (visStart + effMin) - ip;
            if (delta < want) delta = Math.min(want, maxDelta);
        }
        return delta;
    }

    /** Computes {@code (dx, dy)} into {@code outXY[0..1]} for live scroll {@code (scrollX, scrollY)}. */
    public static void computeOffset(Constraint c, float scrollX, float scrollY, float[] outXY) {
        computeOffset(c, scrollX, scrollY, 0f, 0f, outXY);
    }

    /** Computes {@code (dx, dy)} with cumulative sticky ancestor displacement {@code (ancDx, ancDy)}. */
    public static void computeOffset(Constraint c, float scrollX, float scrollY,
                                     float ancDx, float ancDy, float[] outXY) {
        if (c == null) { outXY[0] = 0f; outXY[1] = 0f; return; }
        outXY[0] = clampAxis(c.itemX + ancDx, c.itemW, c.cbX + ancDx, c.cbW, c.vpX, c.vpW, scrollX, c.left, c.right, !c.isRtl);
        outXY[1] = clampAxis(c.itemY + ancDy, c.itemH, c.cbY + ancDy, c.cbH, c.vpY, c.vpH, scrollY, c.top, c.bottom, true);
    }

    /** True when node slot {@code index} is a non-hoisted box with {@code Position::Sticky}. */
    public static boolean isSticky(SceneReader s, TableReader layout, int index) {
        if (layout == null || !s.isLive(index)) return false;
        if (SceneSemantics.displayNone(s, index) || SceneSemantics.displayContents(s, index)) return false;
        if (s.facts().topLayerStatesAt(index) == NvRuntimeAbi.TOP_LAYER_STATE_HOISTED) return false;
        final int r = s.rowOf(layout, index);
        return r >= 0 && layout.u32(r, NvTables.Layout.POSITION) == NvTables.Values.Position.STICKY;
    }

    /** CSS 2.1 Appendix E sibling paint rank: {@code z < 0 < (z == 0, non-sticky) < (z == 0, sticky) < z > 0}. */
    public static long paintRank(int zIndex, boolean isSticky) {
        return (((long) zIndex) << 1) | ((zIndex == 0 && isSticky) ? 1L : 0L);
    }

    /** Reusable stack scratch for bounded DFS over {@code display: contents} (zero per-call allocs). */
    public static final class DfsScratch {
        final int[] parents = new int[NvRuntimeAbi.MAX_TREE_DEPTH];
        final int[] childCursors = new int[NvRuntimeAbi.MAX_TREE_DEPTH];
    }

    /** Resolves normal-flow {@link Constraint} for slot {@code index}, or {@code null} if no active inset clamp. */
    public static Constraint resolve(SceneReader s, TableReader layout, TableReader visual, TableReader scroll,
                                     int index) {
        return resolve(s, layout, visual, scroll, index, null);
    }

    /** Resolves normal-flow {@link Constraint} using optional reusable {@link DfsScratch}. */
    public static Constraint resolve(SceneReader s, TableReader layout, TableReader visual, TableReader scroll,
                                     int index, DfsScratch scratch) {
        if (!isSticky(s, layout, index)) return null;
        final int parentIdx = boxParent(s, index);
        if (parentIdx <= 0) return null;

        int scrollerIdx = 1;
        int cur = parentIdx;
        for (int step = 0; step < NvRuntimeAbi.MAX_TREE_DEPTH && cur > 0; step++) {
            if (isScrollBox(s, visual, scroll, cur)) {
                scrollerIdx = cur;
                break;
            }
            cur = boxParent(s, cur);
        }
        if (!s.isLive(scrollerIdx)) return null;

        final int lRow = s.rowOf(layout, index);
        if (lRow < 0) return null;
        final float vpX = s.x(scrollerIdx), vpY = s.y(scrollerIdx);
        final float vpW = s.width(scrollerIdx), vpH = s.height(scrollerIdx);
        final float surfW = s.isLive(1) ? s.width(1) : vpW;
        final float surfH = s.isLive(1) ? s.height(1) : vpH;
        final float top = resolveInset(layout.length(lRow, NvTables.Layout.INSET_TOP), vpH, surfW, surfH);
        final float right = resolveInset(layout.length(lRow, NvTables.Layout.INSET_RIGHT), vpW, surfW, surfH);
        final float bottom = resolveInset(layout.length(lRow, NvTables.Layout.INSET_BOTTOM), vpH, surfW, surfH);
        final float left = resolveInset(layout.length(lRow, NvTables.Layout.INSET_LEFT), vpW, surfW, surfH);
        if (!Float.isFinite(top) && !Float.isFinite(right) && !Float.isFinite(bottom) && !Float.isFinite(left)) {
            return null;
        }

        // Link directly to nearest ACTIVE sticky ancestor (skipping all-auto sticky intermediates).
        int parentStickyId = 0;
        int stickyDepth = 0;
        cur = parentIdx;
        for (int step = 0; step < NvRuntimeAbi.MAX_TREE_DEPTH && cur > 0 && cur != scrollerIdx; step++) {
            if (isSticky(s, layout, cur) && hasFiniteInset(s, layout, cur, vpW, vpH, surfW, surfH)) {
                if (parentStickyId == 0) parentStickyId = s.nodeId(cur);
                stickyDepth++;
            }
            cur = boxParent(s, cur);
        }

        final boolean rtl = s.facts().layoutDirectionAt(scrollerIdx) == NvRuntimeAbi.LAYOUT_DIR_RTL;
        float cbX = s.x(parentIdx), cbY = s.y(parentIdx), cbW = s.width(parentIdx), cbH = s.height(parentIdx);
        if (parentIdx == scrollerIdx) {
            float minX = 0f, maxW = vpW, maxH = vpH;
            if (scroll != null) {
                final int sr = s.rowOf(scroll, scrollerIdx);
                if (sr >= 0) {
                    if (scroll.isPresent(sr, NvTables.Scroll.VIRTUAL_TOTAL_WIDTH)) {
                        final float vw = scroll.f32(sr, NvTables.Scroll.VIRTUAL_TOTAL_WIDTH);
                        if (Float.isFinite(vw)) maxW = Math.max(maxW, vw);
                    }
                    if (scroll.isPresent(sr, NvTables.Scroll.VIRTUAL_TOTAL_HEIGHT)) {
                        final float vh = scroll.f32(sr, NvTables.Scroll.VIRTUAL_TOTAL_HEIGHT);
                        if (Float.isFinite(vh)) maxH = Math.max(maxH, vh);
                    }
                }
            }
            final int[] stackP = scratch != null ? scratch.parents : new int[NvRuntimeAbi.MAX_TREE_DEPTH];
            final int[] stackK = scratch != null ? scratch.childCursors : new int[NvRuntimeAbi.MAX_TREE_DEPTH];
            int sp = 0;
            stackP[sp] = scrollerIdx;
            stackK[sp++] = 0;
            final int budget = s.nodeCapacity();
            int visited = 0;
            while (sp > 0 && visited < budget) {
                final int stackTop = sp - 1;
                final int p = stackP[stackTop];
                final int k = stackK[stackTop];
                if (k >= s.childCount(p)) {
                    sp--;
                    continue;
                }
                stackK[stackTop] = k + 1;
                visited++;
                final int c = s.resolve(s.childId(p, k));
                if (c <= 0 || s.facts().topLayerStatesAt(c) == NvRuntimeAbi.TOP_LAYER_STATE_HOISTED) continue;
                final int bk = s.facts().boxKindsAt(c);
                if (bk == NvRuntimeAbi.BOX_KIND_NONE) continue;
                if (bk == NvRuntimeAbi.BOX_KIND_CONTENTS) {
                    if (sp < stackP.length && s.childCount(c) > 0) {
                        stackP[sp] = c;
                        stackK[sp++] = 0;
                    }
                    continue;
                }
                final float rx = s.x(c) - vpX;
                if (rtl) minX = Math.min(minX, rx);
                maxW = Math.max(maxW, rx + s.width(c));
                maxH = Math.max(maxH, (s.y(c) - vpY) + s.height(c));
            }
            cbX = rtl ? vpX + minX : vpX;
            cbY = vpY;
            cbW = Math.max(0f, rtl ? Math.max(maxW, vpW - minX) : maxW);
            cbH = Math.max(0f, maxH);
        }
        return new Constraint(s.nodeId(scrollerIdx), parentStickyId, stickyDepth,
                s.x(index), s.y(index), s.width(index), s.height(index),
                cbX, cbY, cbW, cbH, vpX, vpY, vpW, vpH, top, right, bottom, left, rtl);
    }

    private static boolean hasFiniteInset(SceneReader s, TableReader layout, int idx,
                                          float vpW, float vpH, float surfW, float surfH) {
        final int r = s.rowOf(layout, idx);
        if (r < 0) return false;
        return Float.isFinite(resolveInset(layout.length(r, NvTables.Layout.INSET_TOP), vpH, surfW, surfH))
                || Float.isFinite(resolveInset(layout.length(r, NvTables.Layout.INSET_RIGHT), vpW, surfW, surfH))
                || Float.isFinite(resolveInset(layout.length(r, NvTables.Layout.INSET_BOTTOM), vpH, surfW, surfH))
                || Float.isFinite(resolveInset(layout.length(r, NvTables.Layout.INSET_LEFT), vpW, surfW, surfH));
    }

    private static int boxParent(SceneReader s, int index) {
        int raw = s.parent(index);
        for (int step = 0; step < NvRuntimeAbi.MAX_TREE_DEPTH && raw != 0; step++) {
            final int p = s.resolve(raw);
            if (p <= 0) return -1;
            if (p == 1 || s.facts().boxKindsAt(p) != NvRuntimeAbi.BOX_KIND_CONTENTS) return p;
            raw = s.parent(p);
        }
        return -1;
    }

    /**
     * Whether node {@code index} is a CSS scroll container: {@code Scroll.axes}, {@code overflow: scroll | auto | hidden},
     * or a published scroll offset. {@code overflow: clip} is none. The port of {@code StyleCascade::is_scroll_box}.
     */
    static boolean isScrollBox(SceneReader s, TableReader visual, TableReader scroll, int index) {
        if (s.scrollIndexOf(s.nodeId(index)) >= 0) return true;
        if (scroll != null) {
            final int sr = s.rowOf(scroll, index);
            if (sr >= 0 && scroll.u32(sr, NvTables.Scroll.AXES) != NvTables.Values.ScrollAxes.NONE) return true;
        }
        if (visual != null) {
            final int vr = s.rowOf(visual, index);
            if (vr >= 0) {
                final int ox = visual.u32(vr, NvTables.Visual.OVERFLOW_X);
                final int oy = visual.u32(vr, NvTables.Visual.OVERFLOW_Y);
                if (scrolls(ox) || scrolls(oy)) return true;
            }
        }
        return false;
    }

    private static boolean scrolls(int ov) {
        return ov == NvTables.Values.Overflow.SCROLL
                || ov == NvTables.Values.Overflow.AUTO
                || ov == NvTables.Values.Overflow.HIDDEN;
    }

    private static float resolveInset(int word, float axis, float vw, float vh) {
        final int tag = word & NvAbi.LENGTH_TAG_MASK;
        if (tag == NvAbi.LENGTH_TAG_POINTS) {
            final float v = Float.intBitsToFloat(word & ~NvAbi.LENGTH_TAG_MASK);
            return Float.isFinite(v) ? v : Float.NaN;
        }
        if (tag == NvAbi.LENGTH_TAG_PERCENT) {
            final float p = Float.intBitsToFloat(word & ~NvAbi.LENGTH_TAG_MASK);
            return Float.isFinite(p) ? axis * (p / 100f) : Float.NaN;
        }
        if (tag == NvAbi.LENGTH_TAG_EXT) {
            final int ext = word & NvAbi.LENGTH_EXT_MASK;
            final float v = Float.intBitsToFloat(word & ~NvAbi.LENGTH_EXT_MASK);
            if (!Float.isFinite(v)) return Float.NaN;
            if (ext == NvAbi.LENGTH_EXT_VW || ext == NvAbi.LENGTH_EXT_CQW || ext == NvAbi.LENGTH_EXT_CQI) {
                return vw * (v / 100f);
            }
            if (ext == NvAbi.LENGTH_EXT_VH || ext == NvAbi.LENGTH_EXT_DVH || ext == NvAbi.LENGTH_EXT_SVH
                    || ext == NvAbi.LENGTH_EXT_LVH || ext == NvAbi.LENGTH_EXT_CQH || ext == NvAbi.LENGTH_EXT_CQB) {
                return vh * (v / 100f);
            }
            if (ext == NvAbi.LENGTH_EXT_VMIN) return Math.min(vw, vh) * (v / 100f);
            if (ext == NvAbi.LENGTH_EXT_VMAX) return Math.max(vw, vh) * (v / 100f);
        }
        return Float.NaN;
    }
}
