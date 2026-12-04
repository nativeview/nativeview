package io.github.nativeview.modules.charts;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;

/**
 * Pure-JVM deterministic chart geometry engine matching {@code nativeview_charts::{axes, geometry, treemap}}.
 *
 * <p>Computes nice-tick linear/log10 axes, unit formatting, plot margins, bar/stacked-bar rects,
 * line/area polylines, Bruls–Huizing–van Wijk normalized {@code [0..1]×[0..1]} squarified treemaps,
 * and 2D heatmap grids.
 */
public final class ChartLayout {
    private ChartLayout() {}

    public static final class Rect {
        public final float x, y, w, h;
        public Rect(float x, float y, float w, float h) {
            this.x = x;
            this.y = y;
            this.w = w;
            this.h = h;
        }
        public float right() { return x + w; }
        public float bottom() { return y + h; }
        public Rect inset(float dx, float dy) {
            return new Rect(x + dx, y + dy, Math.max(0f, w - dx * 2f), Math.max(0f, h - dy * 2f));
        }
    }

    public static final class AxisTick {
        public final float value;
        public final float position;
        public final String label;
        public AxisTick(float value, float position, String label) {
            this.value = value;
            this.position = position;
            this.label = label;
        }
    }

    public static final class Axis {
        public final float min, max;
        public final ChartModel.AxisScale scale;
        public final List<AxisTick> ticks;
        public Axis(float min, float max, ChartModel.AxisScale scale, List<AxisTick> ticks) {
            this.min = min;
            this.max = max;
            this.scale = scale;
            this.ticks = Collections.unmodifiableList(ticks);
        }
        public float map(float value) {
            if (!Float.isFinite(value)) return 0f;
            if (scale == ChartModel.AxisScale.LOG10) {
                final double lo = Math.log10(Math.max(min, 1e-12));
                final double hi = Math.log10(Math.max(max, 1e-12));
                final double span = hi - lo;
                if (!Double.isFinite(span) || span <= 0.0) return 0f;
                final double lv = Math.log10(Math.max(value, Math.max(min, 1e-12)));
                return (float) Math.max(0.0, Math.min(1.0, (lv - lo) / span));
            }
            final double span = (double) max - (double) min;
            if (!Double.isFinite(span) || span <= 0.0) return 0f;
            return (float) Math.max(0.0, Math.min(1.0, ((double) value - (double) min) / span));
        }
    }

    public static final class BarRect {
        public final int seriesIdx, pointIdx;
        public final Rect rect;
        public final ChartModel.ColorSlot colorSlot;
        public final float value;
        public BarRect(int seriesIdx, int pointIdx, Rect rect, ChartModel.ColorSlot colorSlot, float value) {
            this.seriesIdx = seriesIdx;
            this.pointIdx = pointIdx;
            this.rect = rect;
            this.colorSlot = colorSlot;
            this.value = value;
        }
    }

    public static final class TreemapTileRect {
        public final int groupIdx, itemIdx;
        public final Rect normRect;
        public final ChartModel.TreemapItem item;
        public final boolean showLabel, showDetail;
        public TreemapTileRect(int groupIdx, int itemIdx, Rect normRect, ChartModel.TreemapItem item, boolean showLabel, boolean showDetail) {
            this.groupIdx = groupIdx;
            this.itemIdx = itemIdx;
            this.normRect = normRect;
            this.item = item;
            this.showLabel = showLabel;
            this.showDetail = showDetail;
        }
    }

    public static final class TreemapGroupRect {
        public final int groupIdx;
        public final Rect normRect;
        public final ChartModel.TreemapGroup group;
        public final boolean showHeader;
        public TreemapGroupRect(int groupIdx, Rect normRect, ChartModel.TreemapGroup group, boolean showHeader) {
            this.groupIdx = groupIdx;
            this.normRect = normRect;
            this.group = group;
            this.showHeader = showHeader;
        }
    }

    public static final class Treemap {
        public final List<TreemapGroupRect> groups;
        public final List<TreemapTileRect> tiles;
        public Treemap(List<TreemapGroupRect> groups, List<TreemapTileRect> tiles) {
            this.groups = Collections.unmodifiableList(groups);
            this.tiles = Collections.unmodifiableList(tiles);
        }
    }

    public static final class HeatmapCellRect {
        public final Rect rect;
        public final ChartModel.HeatmapCell cell;
        public HeatmapCellRect(Rect rect, ChartModel.HeatmapCell cell) {
            this.rect = rect;
            this.cell = cell;
        }
    }

    public static boolean isHorizontalBar(ChartModel.Spec spec) {
        return spec.horizontal && (spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR);
    }

    public static boolean isCartesian(ChartModel.Spec spec) {
        return spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR
                || spec.kind == ChartModel.Kind.LINE || spec.kind == ChartModel.Kind.AREA;
    }

    private static double clampFiniteDouble(double v) {
        if (!Double.isFinite(v)) return v > 0.0 ? Float.MAX_VALUE : -Float.MAX_VALUE;
        return Math.max(-(double) Float.MAX_VALUE, Math.min((double) Float.MAX_VALUE, v));
    }

    private static float clampFiniteFloat(double v) {
        return (float) clampFiniteDouble(v);
    }

    public static String formatAxisValue(double value, ChartModel.AxisFormat fmt) {
        if (!Double.isFinite(value)) return "0";
        final double v = Math.abs(value) < 1e-15 ? 0.0 : value;
        switch (fmt) {
            case PERCENT: return compactDecimal(v, 1) + "%";
            case DURATION_NS: {
                final double av = Math.abs(v);
                if (av < 1_000.0) return compactDecimal(v, 0) + "ns";
                if (av < 1_000_000.0) return compactDecimal(v / 1_000.0, 1) + "µs";
                if (av < 1_000_000_000.0) return compactDecimal(v / 1_000_000.0, 1) + "ms";
                return compactDecimal(v / 1_000_000_000.0, 2) + "s";
            }
            case BYTES: {
                final double av = Math.abs(v);
                if (av < 1_024.0) return compactDecimal(v, 0) + "B";
                if (av < 1_048_576.0) return compactDecimal(v / 1_024.0, 1) + "KB";
                if (av < 1_073_741_824.0) return compactDecimal(v / 1_048_576.0, 1) + "MB";
                return compactDecimal(v / 1_073_741_824.0, 2) + "GB";
            }
            case NUMBER:
            case AUTO:
            default: {
                final double av = Math.abs(v);
                if (av >= 1.0e15) return String.format(Locale.ROOT, "%.2e", v);
                if (av >= 1_000_000.0) return compactDecimal(v / 1_000_000.0, 1) + "M";
                if (av >= 10_000.0) return compactDecimal(v / 1_000.0, 1) + "k";
                if (av > 0.0 && av < 1.0e-3) return String.format(Locale.ROOT, "%.0e", v);
                if (av > 0.0 && av < 1.0e-2) return compactDecimal(v, 3);
                return compactDecimal(v, 2);
            }
        }
    }

    private static String compactDecimal(double value, int maxDecimals) {
        final double v = Math.abs(value) < 1e-15 ? 0.0 : value;
        if (Math.abs(v) >= 9.0e18) {
            return String.format(Locale.ROOT, "%.2e", v);
        }
        if (maxDecimals == 0 || Math.abs(v - Math.rint(v)) < 1e-6) {
            return Long.toString(Math.round(v));
        }
        String s = String.format(Locale.ROOT, "%." + maxDecimals + "f", v);
        int end = s.length();
        while (end > 0 && s.charAt(end - 1) == '0') end--;
        if (end > 0 && s.charAt(end - 1) == '.') end--;
        return s.substring(0, end);
    }

    /** Selects non-overlapping X-axis tick indices matching {@code nativeview_charts::select_x_tick_indices}. */
    public static int[] selectXTickIndices(int count, float availableWidth, float minSlotPx) {
        if (count <= 0) return new int[0];
        if (count == 1) return new int[] {0};
        final float minSlot = (Float.isFinite(minSlotPx) && minSlotPx > 1f) ? minSlotPx : 56f;
        final float width = (Float.isFinite(availableWidth) && availableWidth > 0f) ? availableWidth : minSlot;
        final int maxLabels = Math.max(2, Math.min(count, (int) Math.floor(width / minSlot)));
        if (maxLabels >= count) {
            final int[] all = new int[count];
            for (int i = 0; i < count; i++) all[i] = i;
            return all;
        }
        final int stride = Math.max(1, ((count - 1) + (maxLabels - 2)) / (maxLabels - 1));
        final int[] tmp = new int[maxLabels + 2];
        int len = 0;
        for (int i = 0; i < count; i += stride) tmp[len++] = i;
        if (len > 0 && tmp[len - 1] != count - 1) {
            final float gap = (count - 1 - tmp[len - 1]) * (width / (count - 1));
            if (gap < minSlot * 0.7f && len > 1) len--;
            tmp[len++] = count - 1;
        }
        final int[] out = new int[len];
        System.arraycopy(tmp, 0, out, 0, len);
        return out;
    }

    /** Truncates {@code text} to at most {@code maxChars} Unicode code points, appending {@code …}. */
    public static String truncateLabel(String text, int maxChars) {
        if (text == null || maxChars <= 0) return "";
        final int cpCount = text.codePointCount(0, text.length());
        if (cpCount <= maxChars) return text;
        if (maxChars == 1) return "…";
        final int endIdx = text.offsetByCodePoints(0, maxChars - 1);
        return text.substring(0, endIdx) + "…";
    }

    public static double niceNumber(double range, boolean round) {
        if (!Double.isFinite(range) || range <= 0.0) return 1.0;
        final double exp = Math.floor(Math.log10(range));
        final double pow10 = Math.pow(10.0, exp);
        final double frac = range / pow10;
        final double nice;
        if (round) {
            if (frac < 1.5) nice = 1.0;
            else if (frac < 3.0) nice = 2.0;
            else if (frac < 7.0) nice = 5.0;
            else nice = 10.0;
        } else {
            if (frac <= 1.0) nice = 1.0;
            else if (frac <= 2.0) nice = 2.0;
            else if (frac <= 5.0) nice = 5.0;
            else nice = 10.0;
        }
        return nice * pow10;
    }

    public static Rect computePlotRect(ChartModel.Spec spec, float width, float height) {
        return computePlotRect(spec, width, height, 1f);
    }

    public static Rect computePlotRect(ChartModel.Spec spec, float width, float height, float density) {
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float w = (Float.isFinite(width) && width > 1f) ? width : 640f * d;
        final float h = (Float.isFinite(height) && height > 1f) ? height : 320f * d;
        if (spec.kind == ChartModel.Kind.SPARKLINE) {
            final float pad = Math.min(2f * d, Math.min(w * 0.1f, h * 0.1f));
            return new Rect(pad, pad, Math.max(1f, w - pad * 2f), Math.max(1f, h - pad * 2f));
        }
        final float top = (spec.showLegend && !spec.series.isEmpty() && isCartesian(spec)) ? 28f * d : 12f * d;
        final float left, right, bottom;
        if (spec.kind == ChartModel.Kind.TREEMAP) {
            left = 4f * d; right = 4f * d; bottom = 4f * d;
        } else if (spec.kind == ChartModel.Kind.HEATMAP) {
            left = (spec.yLabels.isEmpty() ? 12f : 72f) * d;
            right = 12f * d;
            bottom = (spec.xLabels.isEmpty() ? 12f : 26f) * d;
        } else if (isHorizontalBar(spec)) {
            left = (spec.showAxes ? (spec.xLabels.isEmpty() ? 44f : 84f) : 12f) * d;
            right = 20f * d;
            bottom = (spec.showAxes ? 26f : 10f) * d;
        } else {
            left = (spec.showAxes ? 54f : 10f) * d;
            right = 16f * d;
            bottom = (spec.showAxes ? (spec.xTitle.isEmpty() ? 28f : 40f) : 10f) * d;
        }
        return new Rect(left, top, Math.max(1f, w - left - right), Math.max(1f, h - top - bottom));
    }

    public static int categoryCount(ChartModel.Spec spec) {
        int max = spec.xLabels.size();
        for (ChartModel.Series s : spec.series) max = Math.max(max, s.points.size());
        return max;
    }

    public static Axis computeValueAxis(ChartModel.Spec spec, int maxTicks) {
        final int target = Math.max(2, Math.min(12, maxTicks));
        final boolean isLog = spec.yScale == ChartModel.AxisScale.LOG10;
        double lo = Double.POSITIVE_INFINITY, hi = Double.NEGATIVE_INFINITY;
        if (spec.kind == ChartModel.Kind.STACKED_BAR) {
            final int count = categoryCount(spec);
            for (int i = 0; i < count; i++) {
                double pos = 0.0, neg = 0.0;
                for (ChartModel.Series s : spec.series) {
                    if (i < s.points.size()) {
                        final float y = s.points.get(i).y;
                        if (Float.isFinite(y)) { if (y >= 0f) pos += y; else neg += y; }
                    }
                }
                if (isLog) {
                    if (pos > 0.0) { lo = Math.min(lo, pos); hi = Math.max(hi, pos); }
                } else {
                    lo = Math.min(lo, neg);
                    hi = Math.max(hi, pos);
                }
            }
        } else {
            for (ChartModel.Series s : spec.series) {
                for (ChartModel.DataPoint pt : s.points) {
                    if (Float.isFinite(pt.y) && (!isLog || pt.y > 0f)) {
                        lo = Math.min(lo, pt.y);
                        hi = Math.max(hi, pt.y);
                    }
                }
            }
        }
        for (ChartModel.ReferenceLine r : spec.referenceLines) {
            if (r.axis == ChartModel.AXIS_Y && Float.isFinite(r.value) && (!isLog || r.value > 0f)) {
                lo = Math.min(lo, r.value);
                hi = Math.max(hi, r.value);
            }
        }
        if (!Double.isFinite(lo) || !Double.isFinite(hi)) {
            lo = isLog ? 1.0 : 0.0;
            hi = isLog ? 10.0 : 1.0;
        }
        final boolean hasForcedMin = spec.hasYMin && Float.isFinite(spec.yMin);
        final boolean hasForcedMax = spec.hasYMax && Float.isFinite(spec.yMax);
        if (hasForcedMin) lo = spec.yMin;
        if (hasForcedMax) hi = spec.yMax;
        if (hi < lo) { final double t = lo; lo = hi; hi = t; }

        if (isLog) {
            final double minLog = 1e-12;
            final int minExp = -12, maxExp = 38;
            final double minPos;
            if (lo > 0.0) minPos = Math.max(lo, minLog);
            else if (hi > 0.0) minPos = Math.max(Math.max(hi, minLog) / 10.0, minLog);
            else minPos = 1.0;
            final double maxPos = Math.max(hi, minPos * 10.0);
            final int expLo = Math.max(minExp, Math.min(maxExp - 1, (int) Math.floor(Math.log10(minPos) + 1e-6)));
            final int expHi = Math.max(expLo + 1, Math.min(maxExp, (int) Math.ceil(Math.log10(maxPos) - 1e-6)));
            final double niceMin = Math.pow(10.0, expLo), niceMax = Math.pow(10.0, expHi);
            final double span = Math.max(1.0, (double) (expHi - expLo));
            final int totalDecades = expHi - expLo + 1;
            final int stride = Math.max(1, (totalDecades + target - 1) / target);
            final List<AxisTick> ticks = new ArrayList<>();
            for (int e = expLo; e <= expHi; e += stride) {
                final double val = Math.pow(10.0, e);
                ticks.add(new AxisTick(
                        clampFiniteFloat(val),
                        (float) Math.max(0.0, Math.min(1.0, (e - expLo) / span)),
                        formatAxisValue(val, spec.yFormat)));
            }
            if (ticks.isEmpty() || Math.abs(ticks.get(ticks.size() - 1).position - 1f) > 1e-3f) {
                ticks.add(new AxisTick(clampFiniteFloat(niceMax), 1f, formatAxisValue(niceMax, spec.yFormat)));
            }
            return new Axis(clampFiniteFloat(niceMin), clampFiniteFloat(niceMax), ChartModel.AxisScale.LOG10, ticks);
        }

        if (!hasForcedMin && lo > 0.0) lo = 0.0;
        if (Math.abs(hi - lo) < 1e-9) {
            if (hi == 0.0) {
                hi = (spec.yFormat == ChartModel.AxisFormat.PERCENT) ? 100.0 : 1.0;
            } else {
                final double pad = Math.abs(hi) * 0.2;
                lo -= pad;
                hi += pad;
            }
        }
        final double niceRange = niceNumber(hi - lo, false);
        final double step = Math.max(1e-9, niceNumber(niceRange / (target - 1), true));
        final double niceMin = clampFiniteDouble(hasForcedMin ? lo : Math.floor(lo / step) * step);
        final double niceMax = clampFiniteDouble(hasForcedMax ? hi : Math.ceil(hi / step) * step);
        final double span = Math.max(1e-9, niceMax - niceMin);
        final long startIdx = (long) Math.ceil(niceMin / step);
        final long endIdx = (long) Math.floor(niceMax / step);
        final long rawCount = (endIdx >= startIdx) ? (endIdx - startIdx + 1L) : 0L;
        final List<AxisTick> ticks = new ArrayList<>();
        if (rawCount <= 1L) {
            ticks.add(new AxisTick(clampFiniteFloat(niceMin), 0f, formatAxisValue(niceMin, spec.yFormat)));
            ticks.add(new AxisTick(clampFiniteFloat(niceMax), 1f, formatAxisValue(niceMax, spec.yFormat)));
        } else {
            final long stride = rawCount > 24L ? Math.max(1L, ((rawCount - 1L) + 22L) / 23L) : 1L;
            long lastEmitted = startIdx;
            for (long idx = startIdx; idx <= endIdx; ) {
                double val = idx * step;
                if (Math.abs(val) < step * 1e-6) val = 0.0;
                ticks.add(new AxisTick(
                        clampFiniteFloat(val),
                        (float) Math.max(0.0, Math.min(1.0, (val - niceMin) / span)),
                        formatAxisValue(val, spec.yFormat)));
                lastEmitted = idx;
                if (idx > Long.MAX_VALUE - stride) break;
                idx += stride;
            }
            if (stride > 1L && lastEmitted < endIdx) {
                double val = endIdx * step;
                if (Math.abs(val) < step * 1e-6) val = 0.0;
                ticks.add(new AxisTick(
                        clampFiniteFloat(val),
                        (float) Math.max(0.0, Math.min(1.0, (val - niceMin) / span)),
                        formatAxisValue(val, spec.yFormat)));
            }
        }
        return new Axis(clampFiniteFloat(niceMin), clampFiniteFloat(niceMax), ChartModel.AxisScale.LINEAR, ticks);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis) {
        return computeBars(spec, plot, axis, 1f);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis, float density) {
        final int cats = categoryCount(spec);
        final int nSeries = spec.series.size();
        if (cats == 0 || nSeries == 0) return Collections.emptyList();
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final List<BarRect> out = new ArrayList<>(cats * nSeries);
        final boolean stacked = spec.kind == ChartModel.Kind.STACKED_BAR;
        final boolean horiz = isHorizontalBar(spec);
        final boolean isLog = axis.scale == ChartModel.AxisScale.LOG10 || spec.yScale == ChartModel.AxisScale.LOG10;
        final float zeroFrac = axis.map(0f);

        for (int ci = 0; ci < cats; ci++) {
            final float slot = (horiz ? plot.h : plot.w) / cats;
            final float pad = Math.max(2f * d, Math.min((horiz ? 10f : 12f) * d, slot * 0.16f));
            final float avail = Math.max(2f * d, slot - pad * 2f);
            final float base = (horiz ? plot.y : plot.x) + ci * slot + pad;
            if (stacked) {
                float posAcc = 0f, negAcc = 0f;
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (ci >= s.points.size()) continue;
                    final float y = s.points.get(ci).y;
                    if (!Float.isFinite(y) || y == 0f || (isLog && y <= 0f)) continue;
                    final float v0 = y >= 0f ? posAcc : (negAcc + y);
                    final float v1 = y >= 0f ? (posAcc + y) : negAcc;
                    if (y >= 0f) posAcc += y; else negAcc += y;
                    if (horiz) {
                        final float x0 = plot.x + axis.map(v0) * plot.w, x1 = plot.x + axis.map(v1) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(x0, x1), base, Math.max(1f * d, Math.abs(x1 - x0)), avail), s.colorSlot, y));
                    } else {
                        final float y0 = plot.bottom() - axis.map(v0) * plot.h, y1 = plot.bottom() - axis.map(v1) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base, Math.min(y0, y1), avail, Math.max(1f * d, Math.abs(y1 - y0))), s.colorSlot, y));
                    }
                }
            } else {
                final float gap = nSeries > 1 ? 2f * d : 0f;
                final float bw = Math.max(2f * d, (avail - gap * (nSeries - 1)) / nSeries);
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (ci >= s.points.size()) continue;
                    final float y = s.points.get(ci).y;
                    if (!Float.isFinite(y) || (isLog && y <= 0f)) continue;
                    if (horiz) {
                        final float zx = plot.x + zeroFrac * plot.w, vx = plot.x + axis.map(y) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(zx, vx), base + si * (bw + gap), Math.max(y == 0f ? 0f : 1f * d, Math.abs(vx - zx)), bw), s.colorSlot, y));
                    } else {
                        final float zy = plot.bottom() - zeroFrac * plot.h, vy = plot.bottom() - axis.map(y) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base + si * (bw + gap), Math.min(zy, vy), bw, Math.max(y == 0f ? 0f : 1f * d, Math.abs(vy - zy))), s.colorSlot, y));
                    }
                }
            }
        }
        return out;
    }

    public static float lineXAt(int idx, int count, Rect plot) {
        return count <= 1 ? plot.x + plot.w * 0.5f : plot.x + ((float) idx / (count - 1)) * plot.w;
    }

    public static Treemap computeTreemap(ChartModel.Spec spec, float refW, float refH) {
        final float wPx = (Float.isFinite(refW) && refW > 1f) ? refW : 640f;
        final float hPx = (Float.isFinite(refH) && refH > 1f) ? refH : 360f;
        final List<GroupEntry> entries = new ArrayList<>();
        for (int gi = 0; gi < spec.treemapGroups.size(); gi++) {
            final ChartModel.TreemapGroup g = spec.treemapGroups.get(gi);
            final List<ItemEntry> items = new ArrayList<>();
            double total = 0.0;
            for (int ii = 0; ii < g.items.size(); ii++) {
                final double eff = effectiveWeight(spec.weighting, g.items.get(ii).weight);
                if (eff > 0.0) { total += eff; items.add(new ItemEntry(ii, g.items.get(ii), eff)); }
            }
            if (total > 0.0) entries.add(new GroupEntry(gi, g, total, items));
        }
        if (entries.isEmpty()) return new Treemap(Collections.emptyList(), Collections.emptyList());
        entries.sort(Comparator.comparingDouble((GroupEntry e) -> -e.total).thenComparingInt(e -> e.groupIdx));
        final double[] gWeights = new double[entries.size()];
        for (int i = 0; i < entries.size(); i++) gWeights[i] = entries.get(i).total;
        final Rect[] gRects = squarify(gWeights, new Rect(0f, 0f, 1f, 1f), wPx, hPx);

        final float gGapX = Math.min(3f / wPx, 0.02f), gGapY = Math.min(3f / hPx, 0.02f);
        final float tGapX = Math.min(1.5f / wPx, 0.01f), tGapY = Math.min(1.5f / hPx, 0.01f);
        final float hdrH = Math.min(22f / hPx, 0.18f);
        final List<TreemapGroupRect> outGroups = new ArrayList<>(entries.size());
        final List<TreemapTileRect> outTiles = new ArrayList<>();

        for (int i = 0; i < entries.size(); i++) {
            final GroupEntry ge = entries.get(i);
            final Rect r = entries.size() > 1 ? gRects[i].inset(gGapX, gGapY) : gRects[i];
            final boolean showHeader = !ge.group.label.isEmpty() && r.w * wPx >= 54f && r.h * hPx >= 44f;
            final Rect content;
            if (showHeader) {
                final float hh = Math.min(hdrH, r.h * 0.35f);
                content = new Rect(r.x, r.y + hh, r.w, Math.max(0f, r.h - hh)).inset(tGapX, tGapY);
            } else {
                content = r.inset(tGapX, tGapY);
            }
            ge.items.sort(Comparator.comparingDouble((ItemEntry e) -> -e.eff).thenComparingInt(e -> e.itemIdx));
            final double[] tWeights = new double[ge.items.size()];
            for (int k = 0; k < ge.items.size(); k++) tWeights[k] = ge.items.get(k).eff;
            final Rect[] tRects = squarify(tWeights, content, wPx, hPx);
            for (int k = 0; k < ge.items.size(); k++) {
                final Rect tr = tRects[k].inset(tGapX, tGapY);
                final ItemEntry ie = ge.items.get(k);
                final boolean showLbl = tr.w * wPx >= 46f && tr.h * hPx >= 22f;
                final boolean showDet = showLbl && !ie.item.detail.isEmpty() && tr.w * wPx >= 68f && tr.h * hPx >= 40f;
                outTiles.add(new TreemapTileRect(ge.groupIdx, ie.itemIdx, tr, ie.item, showLbl, showDet));
            }
            outGroups.add(new TreemapGroupRect(ge.groupIdx, r, ge.group, showHeader));
        }
        return new Treemap(outGroups, outTiles);
    }

    public static List<HeatmapCellRect> computeHeatmap(ChartModel.Spec spec, Rect plot) {
        return computeHeatmap(spec, plot, 1f);
    }

    public static List<HeatmapCellRect> computeHeatmap(ChartModel.Spec spec, Rect plot, float density) {
        int rows = spec.yLabels.size(), cols = spec.xLabels.size();
        for (ChartModel.HeatmapCell c : spec.heatmapCells) {
            rows = Math.max(rows, c.row + 1);
            cols = Math.max(cols, c.col + 1);
        }
        if (rows == 0 || cols == 0) return Collections.emptyList();
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float gap = 2f * d;
        final float cw = Math.max(2f * d, (plot.w - gap * (cols - 1)) / cols);
        final float ch = Math.max(2f * d, (plot.h - gap * (rows - 1)) / rows);
        final List<HeatmapCellRect> out = new ArrayList<>(spec.heatmapCells.size());
        for (ChartModel.HeatmapCell c : spec.heatmapCells) {
            out.add(new HeatmapCellRect(new Rect(plot.x + c.col * (cw + gap), plot.y + c.row * (ch + gap), cw, ch), c));
        }
        return out;
    }

    /**
     * Hit-tests a treemap or heatmap chart at chart-local coordinates {@code (x, y)} inside
     * {@code (width, height)} at 1x density, matching {@code nativeview_charts::geometry::hit_test_chart}.
     * Returns {@code null} when no tile/cell is hit or for non-selectable chart kinds.
     */
    public static ChartModel.Selection hitTestChart(
            ChartModel.Spec spec, float width, float height, float x, float y) {
        return hitTestChart(spec, width, height, x, y, 1f);
    }

    /**
     * Hit-tests a treemap or heatmap chart at chart-local pixel coordinates {@code (x, y)} inside
     * {@code (width, height)} at {@code density}. Returns {@code null} when no tile/cell is hit.
     */
    public static ChartModel.Selection hitTestChart(
            ChartModel.Spec spec, float width, float height, float x, float y, float density) {
        if (spec == null
                || !Float.isFinite(width)
                || !Float.isFinite(height)
                || width <= 1f
                || height <= 1f
                || !Float.isFinite(x)
                || !Float.isFinite(y)) {
            return null;
        }
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final Rect plot = computePlotRect(spec, width, height, d);
        if (spec.kind == ChartModel.Kind.TREEMAP) {
            final Treemap tm = computeTreemap(spec, plot.w / d, plot.h / d);
            final int tc = tm.tiles.size();
            for (int i = 0; i < tc; i++) {
                final TreemapTileRect t = tm.tiles.get(i);
                final float tx = plot.x + t.normRect.x * plot.w;
                final float ty = plot.y + t.normRect.y * plot.h;
                final float tw = t.normRect.w * plot.w;
                final float th = t.normRect.h * plot.h;
                if (tw >= 1f
                        && th >= 1f
                        && x >= tx
                        && x <= tx + tw
                        && y >= ty
                        && y <= ty + th
                        && t.groupIdx >= 0
                        && t.groupIdx <= 0xFFFF
                        && t.itemIdx >= 0
                        && t.itemIdx <= 0xFFFF) {
                    return new ChartModel.Selection(t.groupIdx, t.itemIdx);
                }
            }
            return null;
        }
        if (spec.kind == ChartModel.Kind.HEATMAP) {
            final List<HeatmapCellRect> cells = computeHeatmap(spec, plot, d);
            final int cc = cells.size();
            for (int i = 0; i < cc; i++) {
                final HeatmapCellRect c = cells.get(i);
                if (x >= c.rect.x
                        && x <= c.rect.right()
                        && y >= c.rect.y
                        && y <= c.rect.bottom()
                        && c.cell.row >= 0
                        && c.cell.row <= 0xFFFF
                        && c.cell.col >= 0
                        && c.cell.col <= 0xFFFF) {
                    return new ChartModel.Selection(c.cell.row, c.cell.col);
                }
            }
            return null;
        }
        return null;
    }

    private static double effectiveWeight(ChartModel.TreemapWeighting w, float raw) {
        if (!Float.isFinite(raw) || raw <= 0f) return 0.0;
        switch (w) {
            case RAW: return raw;
            case SQRT: return Math.sqrt(raw);
            case EQUAL: return 1.0;
            default: return Math.sqrt(raw);
        }
    }

    private static Rect[] squarify(double[] weights, Rect bounds, float wPx, float hPx) {
        final int n = weights.length;
        final Rect[] out = new Rect[n];
        for (int i = 0; i < n; i++) out[i] = new Rect(0f, 0f, 0f, 0f);
        if (n == 0 || bounds.w <= 0f || bounds.h <= 0f) return out;
        double total = 0.0;
        for (double w : weights) total += Math.max(0.0, w);
        if (total <= 0.0) return out;

        double rx = bounds.x * wPx, ry = bounds.y * hPx, rw = bounds.w * wPx, rh = bounds.h * hPx;
        final double totalArea = rw * rh;
        final double[] areas = new double[n];
        for (int i = 0; i < n; i++) areas[i] = (Math.max(0.0, weights[i]) / total) * totalArea;

        int i = 0;
        while (i < n && rw > 1e-6 && rh > 1e-6) {
            final double shortSide = Math.min(rw, rh);
            int rowEnd = i + 1;
            double rowSum = areas[i];
            double bestWorst = worstAspect(areas, i, rowEnd, rowSum, shortSide);
            while (rowEnd < n) {
                final double candSum = rowSum + areas[rowEnd];
                final double candWorst = worstAspect(areas, i, rowEnd + 1, candSum, shortSide);
                if (candWorst <= bestWorst) { rowSum = candSum; bestWorst = candWorst; rowEnd++; }
                else break;
            }
            if (rw >= rh) {
                final double colW = Math.min(rowSum / rh, rw);
                double cy = ry;
                for (int k = i; k < rowEnd; k++) {
                    final double ch = colW > 1e-9 ? Math.min(areas[k] / colW, ry + rh - cy) : 0.0;
                    out[k] = new Rect((float) (rx / wPx), (float) (cy / hPx), (float) (colW / wPx), (float) (ch / hPx));
                    cy += ch;
                }
                rx += colW; rw = Math.max(0.0, rw - colW);
            } else {
                final double rowH = Math.min(rowSum / rw, rh);
                double cx = rx;
                for (int k = i; k < rowEnd; k++) {
                    final double cw = rowH > 1e-9 ? Math.min(areas[k] / rowH, rx + rw - cx) : 0.0;
                    out[k] = new Rect((float) (cx / wPx), (float) (ry / hPx), (float) (cw / wPx), (float) (rowH / hPx));
                    cx += cw;
                }
                ry += rowH; rh = Math.max(0.0, rh - rowH);
            }
            i = rowEnd;
        }
        return out;
    }

    private static double worstAspect(double[] areas, int start, int end, double sum, double shortSide) {
        if (start >= end || sum <= 0.0 || shortSide <= 0.0) return Double.POSITIVE_INFINITY;
        final double s2 = sum * sum, w2 = shortSide * shortSide;
        double minA = Double.POSITIVE_INFINITY, maxA = 0.0;
        for (int i = start; i < end; i++) {
            if (areas[i] > 0.0) { minA = Math.min(minA, areas[i]); maxA = Math.max(maxA, areas[i]); }
        }
        if (!Double.isFinite(minA) || minA <= 0.0) return Double.POSITIVE_INFINITY;
        return Math.max((w2 * maxA) / s2, s2 / (w2 * minA));
    }

    private static final class GroupEntry {
        final int groupIdx;
        final ChartModel.TreemapGroup group;
        final double total;
        final List<ItemEntry> items;
        GroupEntry(int groupIdx, ChartModel.TreemapGroup group, double total, List<ItemEntry> items) {
            this.groupIdx = groupIdx; this.group = group; this.total = total; this.items = items;
        }
    }

    private static final class ItemEntry {
        final int itemIdx;
        final ChartModel.TreemapItem item;
        final double eff;
        ItemEntry(int itemIdx, ChartModel.TreemapItem item, double eff) {
            this.itemIdx = itemIdx; this.item = item; this.eff = eff;
        }
    }
}
