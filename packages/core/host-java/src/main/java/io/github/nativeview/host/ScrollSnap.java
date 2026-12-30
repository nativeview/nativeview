package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.Arrays;

/**
 * Shared single-pass item-level scroll-snap solver for JVM / Android Views / Jetpack Compose hosts.
 * Matches Rust {@code nativeview_layout::scene::scroll::snap} and C++ {@code nv::host::resolve_scene_scroll_snap}.
 */
public final class ScrollSnap {
    private static final float SNAP_EPS = 0.5f;
    private static final float TIE_EPS = 1e-4f;

    private ScrollSnap() {}

    /**
     * What a scroll container snaps to: its {@code scroll-snap-type}, {@code scroll-padding}, and the boxes of
     * its items (dp, from its origin) in document order. The index of an item is its place in that order.
     */
    public static final class Config {
        private static final int BOX = 4;
        public final int snapAxis;
        public final int strictness;
        public final float padTop, padRight, padBottom, padLeft;
        public final boolean isRtl;
        private float[] boxes = new float[8 * BOX];
        private byte[] aligns = new byte[8];
        private byte[] stops = new byte[8];
        private int count;

        public Config(
                int snapAxis, int strictness,
                float padTop, float padRight, float padBottom, float padLeft,
                boolean isRtl) {
            this.snapAxis = snapAxis;
            this.strictness = strictness;
            this.padTop = padTop;
            this.padRight = padRight;
            this.padBottom = padBottom;
            this.padLeft = padLeft;
            this.isRtl = isRtl;
        }

        /** Adds the next item in document order. */
        public Config item(float x, float y, float width, float height, int align, int stop) {
            if (count == aligns.length) {
                boxes = Arrays.copyOf(boxes, boxes.length * 2);
                aligns = Arrays.copyOf(aligns, count * 2);
                stops = Arrays.copyOf(stops, count * 2);
            }
            final int at = count * BOX;
            boxes[at] = x;
            boxes[at + 1] = y;
            boxes[at + 2] = width;
            boxes[at + 3] = height;
            aligns[count] = (byte) align;
            stops[count++] = (byte) stop;
            return this;
        }

        public int itemCount() {
            return count;
        }

        /** Start of item {@code index} along an axis, from the origin of the container. */
        public float start(int index, boolean horizontal) {
            return boxes[index * BOX + (horizontal ? 0 : 1)];
        }

        /** Size of item {@code index} along an axis. */
        public float extent(int index, boolean horizontal) {
            return boxes[index * BOX + (horizontal ? 2 : 3)];
        }

        public boolean snapsX() {
            return snapAxis == NvTables.Values.ScrollSnapAxis.X || snapAxis == NvTables.Values.ScrollSnapAxis.BOTH;
        }

        public boolean snapsY() {
            return snapAxis == NvTables.Values.ScrollSnapAxis.Y || snapAxis == NvTables.Values.ScrollSnapAxis.BOTH;
        }
    }

    /** Resolved single-axis snap target and 0-based item index. */
    public static final class AxisResult {
        public final float offset;
        public final int itemIndex;

        public AxisResult(float offset, int itemIndex) {
            this.offset = offset;
            this.itemIndex = itemIndex;
        }
    }

    /** Resolved 2D scroll-snap landing target and optional 0-based item index ({@code 0} = none). */
    public static final class Result {
        public final float x, y;
        public final boolean snappedX, snappedY;
        public final int itemIndexPlusOne;

        public Result(float x, float y, boolean snappedX, boolean snappedY, int itemIndexPlusOne) {
            this.x = x;
            this.y = y;
            this.snappedX = snappedX;
            this.snappedY = snappedY;
            this.itemIndexPlusOne = itemIndexPlusOne;
        }

        public boolean snapped() {
            return snappedX || snappedY;
        }
    }

    /**
     * What scroll container {@code containerId} snaps to in {@code s}, or {@code null} without a snap axis.
     * Read it when a gesture ends: an item can mount or move without its container changing.
     *
     * <p>As in CSS, an item belongs to its nearest scroll container, however many boxes are between them. The
     * walk goes down through every box without {@code scroll-snap-align}, and leaves out what
     * {@code display: none} hides ({@code display: contents} has no box, but its children do), what does not
     * scroll with the container ({@code position: fixed} and top-layer nodes), what is in a nested scroll
     * container (which can be an item itself), and what is in another item: nested snap areas are not supported.
     *
     * <p>The port of {@code nativeview_layout::for_each_snap_item} ([INV:scroll-snap-conformance]).
     */
    public static Config of(SceneReader s, int containerId) {
        final int index = s.resolve(containerId);
        final TableReader scroll = s.findTable(NvTables.Scroll.KEY);
        final int r = index > 0 && scroll != null ? s.rowOf(scroll, index) : -1;
        if (r < 0) return null;
        final int snapAxis = scroll.u32(r, NvTables.Scroll.SCROLL_SNAP_AXIS);
        if (snapAxis == NvTables.Values.ScrollSnapAxis.NONE) return null;
        final Config config = new Config(
                snapAxis, scroll.u32(r, NvTables.Scroll.SCROLL_SNAP_STRICTNESS),
                scroll.u32(r, NvTables.Scroll.SCROLL_PADDING_TOP), scroll.u32(r, NvTables.Scroll.SCROLL_PADDING_RIGHT),
                scroll.u32(r, NvTables.Scroll.SCROLL_PADDING_BOTTOM), scroll.u32(r, NvTables.Scroll.SCROLL_PADDING_LEFT),
                s.facts().layoutDirectionAt(index) == NvRuntimeAbi.LAYOUT_DIR_RTL);
        final TableReader layout = s.findTable(NvTables.Layout.KEY);
        if (layout != null) {
            addItems(s, layout, s.findTable(NvTables.Visual.KEY), scroll, index, 0,
                    SceneSemantics.finite(s.x(index), 0f), SceneSemantics.finite(s.y(index), 0f), config);
        }
        return config;
    }

    private static void addItems(
            SceneReader s, TableReader layout, TableReader visual, TableReader scroll,
            int parent, int depth, float originX, float originY, Config config) {
        if (depth > NvRuntimeAbi.MAX_TREE_DEPTH) return;
        final int count = s.childCount(parent);
        for (int k = 0; k < count; k++) {
            final int i = s.resolve(s.childId(parent, k));
            if (i <= 0 || SceneSemantics.displayNone(s, i)
                    || s.facts().topLayerStatesAt(i) == NvRuntimeAbi.TOP_LAYER_STATE_HOISTED) continue;
            if (!SceneSemantics.displayContents(s, i)) {
                final int r = s.rowOf(layout, i);
                if (r >= 0) {
                    if (layout.u32(r, NvTables.Layout.POSITION) == NvTables.Values.Position.FIXED) continue;
                    final int align = layout.u32(r, NvTables.Layout.SCROLL_SNAP_ALIGN);
                    if (align != NvTables.Values.ScrollSnapAlign.NONE) {
                        config.item(
                                SceneSemantics.finite(s.x(i), 0f) - originX, SceneSemantics.finite(s.y(i), 0f) - originY,
                                Math.max(0f, SceneSemantics.finite(s.width(i), 0f)),
                                Math.max(0f, SceneSemantics.finite(s.height(i), 0f)),
                                align, layout.u32(r, NvTables.Layout.SCROLL_SNAP_STOP));
                        continue;
                    }
                }
                if (StickyPosition.isScrollBox(s, visual, scroll, i)) continue;
            }
            addItems(s, layout, visual, scroll, i, depth + 1, originX, originY, config);
        }
    }

    /** Single-source proximity threshold derived from generated {@code NvAbi.SCROLL_SNAP_PROXIMITY_*} constants. */
    public static float proximityThreshold(float snapportSize) {
        if (!Float.isFinite(snapportSize) || !(snapportSize > 0f)) return 0f;
        final float ratio = (float) NvAbi.SCROLL_SNAP_PROXIMITY_RATIO_NUM / (float) NvAbi.SCROLL_SNAP_PROXIMITY_RATIO_DEN;
        return Math.min(snapportSize * ratio, (float) NvAbi.SCROLL_SNAP_PROXIMITY_MAX_PX);
    }

    /** Clamped target scroll offset for a single item span along one axis ({@code Float.NaN} when ineligible). */
    public static float itemSnapOffset(
            float itemStart, float itemExtent, int align,
            float viewport, float minOffset, float maxOffset,
            float padStart, float padEnd, boolean isRtl) {
        if (align == NvTables.Values.ScrollSnapAlign.NONE
                || !Float.isFinite(itemStart) || !Float.isFinite(itemExtent)
                || !Float.isFinite(viewport) || !(viewport > 0f)
                || !Float.isFinite(minOffset) || !Float.isFinite(maxOffset)) {
            return Float.NaN;
        }
        final float ps = Float.isFinite(padStart) ? Math.max(0f, Math.min(padStart, viewport)) : 0f;
        final float pe = Float.isFinite(padEnd) ? Math.max(0f, Math.min(padEnd, viewport - ps)) : 0f;
        final float snapportStart = ps;
        final float snapportEnd = Math.max(snapportStart, viewport - pe);
        final float snapportSize = snapportEnd - snapportStart;
        int eff = align;
        if (isRtl) {
            if (eff == NvTables.Values.ScrollSnapAlign.START) eff = NvTables.Values.ScrollSnapAlign.END;
            else if (eff == NvTables.Values.ScrollSnapAlign.END) eff = NvTables.Values.ScrollSnapAlign.START;
        }
        final float raw;
        if (eff == NvTables.Values.ScrollSnapAlign.START) {
            raw = itemStart - snapportStart;
        } else if (eff == NvTables.Values.ScrollSnapAlign.CENTER) {
            raw = (itemStart + 0.5f * itemExtent) - (snapportStart + 0.5f * snapportSize);
        } else if (eff == NvTables.Values.ScrollSnapAlign.END) {
            raw = (itemStart + itemExtent) - snapportEnd;
        } else {
            return Float.NaN;
        }
        if (!Float.isFinite(raw)) return Float.NaN;
        final float lo = Math.min(minOffset, maxOffset);
        final float hi = Math.max(minOffset, maxOffset);
        return Math.max(lo, Math.min(raw, hi));
    }

    /** Single-pass zero-allocation item-level snap solver along one axis. */
    public static AxisResult resolveAxis(
            Config cfg, boolean horizontal,
            float currentOffset, float projectedOffset, float velocity,
            float viewport, float minOffset, float maxOffset,
            boolean forceMandatory) {
        if (cfg == null || cfg.count == 0
                || !Float.isFinite(viewport) || !(viewport > 0f)
                || !Float.isFinite(minOffset) || !Float.isFinite(maxOffset)) {
            return null;
        }
        if (horizontal ? !cfg.snapsX() : !cfg.snapsY()) return null;
        final float lo = Math.min(minOffset, maxOffset);
        final float hi = Math.max(minOffset, maxOffset);
        final float origin = Float.isFinite(currentOffset) ? Math.max(lo, Math.min(currentOffset, hi)) : lo;
        final float projected = Float.isFinite(projectedOffset) ? Math.max(lo, Math.min(projectedOffset, hi)) : origin;
        final float padStart = horizontal ? cfg.padLeft : cfg.padTop;
        final float padEnd = horizontal ? cfg.padRight : cfg.padBottom;
        final boolean isRtl = horizontal && cfg.isRtl;
        final float ps = Float.isFinite(padStart) ? Math.max(0f, Math.min(padStart, viewport)) : 0f;
        final float pe = Float.isFinite(padEnd) ? Math.max(0f, Math.min(padEnd, viewport - ps)) : 0f;
        final float snapportSize = Math.max(0f, viewport - ps - pe);
        final boolean movingForward = projected > origin + SNAP_EPS;
        final boolean movingBackward = projected < origin - SNAP_EPS;

        boolean hasBest = false;
        float bestDist = 0f, bestOffset = 0f;
        int bestIndex = 0;
        boolean hasBarrier = false;
        float barrierOffset = 0f;
        int barrierIndex = 0;

        // In ascending order, so that of two items at the same distance the first one stays.
        for (int i = 0; i < cfg.count; i++) {
            final float target = itemSnapOffset(
                    cfg.start(i, horizontal), cfg.extent(i, horizontal), cfg.aligns[i], viewport, lo, hi, ps, pe, isRtl);
            if (!Float.isFinite(target)) continue;
            final float dist = Math.abs(target - projected);
            if (!hasBest || dist + TIE_EPS < bestDist) {
                hasBest = true;
                bestDist = dist;
                bestOffset = target;
                bestIndex = i;
            }
            if (cfg.stops[i] == NvTables.Values.ScrollSnapStop.ALWAYS) {
                if (movingForward && target > origin + SNAP_EPS && target < projected - SNAP_EPS) {
                    if (!hasBarrier || target + TIE_EPS < barrierOffset) {
                        hasBarrier = true;
                        barrierOffset = target;
                        barrierIndex = i;
                    }
                } else if (movingBackward && target < origin - SNAP_EPS && target > projected + SNAP_EPS) {
                    if (!hasBarrier || target > barrierOffset + TIE_EPS) {
                        hasBarrier = true;
                        barrierOffset = target;
                        barrierIndex = i;
                    }
                }
            }
        }

        if (hasBarrier) return new AxisResult(barrierOffset, barrierIndex);
        if (!hasBest) return null;
        final int strictness = forceMandatory ? NvTables.Values.ScrollSnapStrictness.MANDATORY : cfg.strictness;
        if (strictness == NvTables.Values.ScrollSnapStrictness.PROXIMITY
                && bestDist > proximityThreshold(snapportSize)) {
            return null;
        }
        return new AxisResult(bestOffset, bestIndex);
    }

    /** Resolves 2D scroll-snap landing target and optional 0-based item index (including paging fallback). */
    public static Result resolve2D(
            Config cfg, int axes, boolean paging,
            float curX, float curY, float projX, float projY, float velX, float velY,
            float vpW, float vpH, float cw, float ch, boolean forceMandatory) {
        return resolve2D(cfg, axes, paging, curX, curY, projX, projY, velX, velY, vpW, vpH, cw, ch, forceMandatory,
                cfg != null && cfg.isRtl);
    }

    /** Direction-aware 2D scroll-snap resolution supporting RTL horizontal scroll range {@code [-maxX, 0]}. */
    public static Result resolve2D(
            Config cfg, int axes, boolean paging,
            float curX, float curY, float projX, float projY, float velX, float velY,
            float vpW, float vpH, float cw, float ch, boolean forceMandatory, boolean isRtl) {
        final boolean rtlX = isRtl || (cfg != null && cfg.isRtl);
        final float maxX = Math.max(0f, (Float.isFinite(cw) && Float.isFinite(vpW)) ? cw - vpW : 0f);
        final float maxY = Math.max(0f, (Float.isFinite(ch) && Float.isFinite(vpH)) ? ch - vpH : 0f);
        final float minX = rtlX ? -maxX : 0f;
        final float hiX = rtlX ? 0f : maxX;
        final float cleanCurX = Float.isFinite(curX) ? Math.max(minX, Math.min(curX, hiX)) : 0f;
        final float cleanCurY = Float.isFinite(curY) ? Math.max(0f, Math.min(curY, maxY)) : 0f;
        float outX = Float.isFinite(projX) ? Math.max(minX, Math.min(projX, hiX)) : cleanCurX;
        float outY = Float.isFinite(projY) ? Math.max(0f, Math.min(projY, maxY)) : cleanCurY;
        final boolean allowX = axes == NvTables.Values.ScrollAxes.HORIZONTAL || axes == NvTables.Values.ScrollAxes.BOTH;
        final boolean allowY = axes == NvTables.Values.ScrollAxes.VERTICAL || axes == NvTables.Values.ScrollAxes.BOTH;

        if (cfg == null) {
            if (!paging) return new Result(outX, outY, false, false, 0);
            final boolean sx = allowX && vpW > 0f;
            final boolean sy = allowY && vpH > 0f;
            if (sx) outX = rtlX ? -SceneSemantics.pagingSnapAxis(-outX, vpW, cw) : SceneSemantics.pagingSnapAxis(outX, vpW, cw);
            if (sy) outY = SceneSemantics.pagingSnapAxis(outY, vpH, ch);
            return new Result(outX, outY, sx, sy, 0);
        }

        final AxisResult resX = (allowX && cfg.snapsX() && vpW > 0f)
                ? resolveAxis(cfg, true, cleanCurX, outX, velX, vpW, minX, hiX, forceMandatory) : null;
        final AxisResult resY = (allowY && cfg.snapsY() && vpH > 0f)
                ? resolveAxis(cfg, false, cleanCurY, outY, velY, vpH, 0f, maxY, forceMandatory) : null;
        if (resX != null) outX = resX.offset;
        if (resY != null) outY = resY.offset;
        final int idxPlusOne;
        if (resX != null && (resY == null || Math.abs(velX) >= Math.abs(velY))) {
            idxPlusOne = resX.itemIndex + 1;
        } else if (resY != null) {
            idxPlusOne = resY.itemIndex + 1;
        } else {
            idxPlusOne = 0;
        }
        return new Result(outX, outY, resX != null, resY != null, idxPlusOne);
    }
}
