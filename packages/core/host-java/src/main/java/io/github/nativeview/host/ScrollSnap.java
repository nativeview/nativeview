package io.github.nativeview.host;

import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.List;

/**
 * Shared single-pass item-level scroll-snap solver for JVM / Android Views / Jetpack Compose hosts.
 * Matches Rust {@code nativeview_layout::scene::scroll::snap} and C++ {@code nv::host::resolve_scene_scroll_snap}.
 */
public final class ScrollSnap {
    private static final float SNAP_EPS = 0.5f;
    private static final float TIE_EPS = 1e-4f;

    private ScrollSnap() {}

    /** One snap-eligible child geometry (container-relative dp) and its 0-based snap item index. */
    public static final class Item {
        public final float x, y, width, height;
        public final int align, stop, index;

        public Item(float x, float y, float width, float height, int align, int stop, int index) {
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
            this.align = align;
            this.stop = stop;
            this.index = index;
        }
    }

    /** Immutable scroll-snap configuration captured for a scroll container when {@code scrollSnapAxis != NONE}. */
    public static final class Config {
        public final int snapAxis;
        public final int strictness;
        public final float padTop, padRight, padBottom, padLeft;
        public final boolean isRtl;
        public final Item[] items;

        public Config(
                int snapAxis, int strictness,
                float padTop, float padRight, float padBottom, float padLeft,
                boolean isRtl, Item[] items) {
            this.snapAxis = snapAxis;
            this.strictness = strictness;
            this.padTop = padTop;
            this.padRight = padRight;
            this.padBottom = padBottom;
            this.padLeft = padLeft;
            this.isRtl = isRtl;
            this.items = items;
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

    /** Captures a scroll container's snap config and snap-aligned children, or {@code null} when snap is {@code NONE}. */
    public static Config capture(SceneReader s, Tables t, int containerIndex) {
        if (s == null || t == null || t.scroll == null || containerIndex <= 0) return null;
        final int sr = s.rowOf(t.scroll, containerIndex);
        if (sr < 0) return null;
        final int snapAxis = t.scroll.u32(sr, NvTables.Scroll.SCROLL_SNAP_AXIS);
        if (snapAxis == NvTables.Values.ScrollSnapAxis.NONE) return null;
        final int strictness = t.scroll.u32(sr, NvTables.Scroll.SCROLL_SNAP_STRICTNESS);
        final float padTop = t.scroll.u32(sr, NvTables.Scroll.SCROLL_PADDING_TOP);
        final float padRight = t.scroll.u32(sr, NvTables.Scroll.SCROLL_PADDING_RIGHT);
        final float padBottom = t.scroll.u32(sr, NvTables.Scroll.SCROLL_PADDING_BOTTOM);
        final float padLeft = t.scroll.u32(sr, NvTables.Scroll.SCROLL_PADDING_LEFT);
        final boolean isRtl = s.facts().layoutDirectionAt(containerIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL;
        final float boxX = SceneSemantics.finite(s.x(containerIndex), 0f);
        final float boxY = SceneSemantics.finite(s.y(containerIndex), 0f);
        final List<Item> items = new ArrayList<>();
        collectSnapChildren(s, t, containerIndex, boxX, boxY, items, 0);
        return new Config(snapAxis, strictness, padTop, padRight, padBottom, padLeft, isRtl, items.toArray(new Item[0]));
    }

    private static void collectSnapChildren(
            SceneReader s, Tables t, int parentIdx, float boxX, float boxY, List<Item> out, int depth) {
        if (depth >= 16) return;
        final int count = s.childCount(parentIdx);
        for (int k = 0; k < count; k++) {
            final int childIdx = s.resolve(s.childId(parentIdx, k));
            if (childIdx <= 0 || !s.isLive(childIdx) || SceneSemantics.displayNone(s, childIdx)) continue;
            if (SceneSemantics.displayContents(s, childIdx)) {
                collectSnapChildren(s, t, childIdx, boxX, boxY, out, depth + 1);
                continue;
            }
            if (t.layout == null) continue;
            final int lr = s.rowOf(t.layout, childIdx);
            if (lr < 0) continue;
            final int align = t.layout.u32(lr, NvTables.Layout.SCROLL_SNAP_ALIGN);
            if (align == NvTables.Values.ScrollSnapAlign.NONE) continue;
            final int stop = t.layout.u32(lr, NvTables.Layout.SCROLL_SNAP_STOP);
            final float cx = SceneSemantics.finite(s.x(childIdx), 0f) - boxX;
            final float cy = SceneSemantics.finite(s.y(childIdx), 0f) - boxY;
            final float cw = Math.max(0f, SceneSemantics.finite(s.width(childIdx), 0f));
            final float ch = Math.max(0f, SceneSemantics.finite(s.height(childIdx), 0f));
            out.add(new Item(cx, cy, cw, ch, align, stop, out.size()));
        }
    }

    /** Single-source proximity threshold derived from generated {@code NvAbi.SCROLL_SNAP_PROXIMITY_*} constants. */
    public static float proximityThreshold(float snapportSize) {
        if (!Float.isFinite(snapportSize) || !(snapportSize > 0f)) return 0f;
        final float ratio = (float) NvAbi.SCROLL_SNAP_PROXIMITY_RATIO_NUM / (float) NvAbi.SCROLL_SNAP_PROXIMITY_RATIO_DEN;
        return Math.min(snapportSize * ratio, (float) NvAbi.SCROLL_SNAP_PROXIMITY_MAX_PX);
    }

    /** Clamped target scroll offset for a single child span along one axis ({@code Float.NaN} when ineligible). */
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
        if (cfg == null || cfg.items.length == 0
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

        for (final Item item : cfg.items) {
            final float start = horizontal ? item.x : item.y;
            final float ext = horizontal ? item.width : item.height;
            final float target = itemSnapOffset(start, ext, item.align, viewport, lo, hi, ps, pe, isRtl);
            if (!Float.isFinite(target)) continue;
            final float dist = Math.abs(target - projected);
            if (!hasBest || dist + TIE_EPS < bestDist
                    || (Math.abs(dist - bestDist) <= TIE_EPS && item.index < bestIndex)) {
                hasBest = true;
                bestDist = dist;
                bestOffset = target;
                bestIndex = item.index;
            }
            if (item.stop == NvTables.Values.ScrollSnapStop.ALWAYS) {
                if (movingForward && target > origin + SNAP_EPS && target < projected - SNAP_EPS) {
                    if (!hasBarrier || target + TIE_EPS < barrierOffset
                            || (Math.abs(target - barrierOffset) <= TIE_EPS && item.index < barrierIndex)) {
                        hasBarrier = true;
                        barrierOffset = target;
                        barrierIndex = item.index;
                    }
                } else if (movingBackward && target < origin - SNAP_EPS && target > projected + SNAP_EPS) {
                    if (!hasBarrier || target > barrierOffset + TIE_EPS
                            || (Math.abs(target - barrierOffset) <= TIE_EPS && item.index < barrierIndex)) {
                        hasBarrier = true;
                        barrierOffset = target;
                        barrierIndex = item.index;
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
