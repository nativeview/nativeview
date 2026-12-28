package io.github.nativeview.modules.charts;

import java.util.ArrayList;
import java.util.Collections;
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
                || spec.kind == ChartModel.Kind.LINE || spec.kind == ChartModel.Kind.AREA
                || spec.kind == ChartModel.Kind.COMPOSED;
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
        final boolean isPolar = spec.kind == ChartModel.Kind.PIE || spec.kind == ChartModel.Kind.DONUT;
        final boolean hasY2 = spec.kind == ChartModel.Kind.COMPOSED && spec.hasSecondaryYAxis();
        final float top = (spec.showLegend && !spec.series.isEmpty() && (isCartesian(spec) || isPolar)) ? 28f * d : 12f * d;
        final float left, right, bottom;
        if (spec.kind == ChartModel.Kind.TREEMAP) {
            left = 4f * d; right = 4f * d; bottom = 4f * d;
        } else if (isPolar) {
            left = 12f * d; right = 12f * d; bottom = 12f * d;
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
            right = (spec.showAxes && hasY2 ? 54f : 16f) * d;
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
        return computeValueAxisFor(spec, false, maxTicks);
    }

    public static Axis computeValueAxisFor(ChartModel.Spec spec, boolean secondary, int maxTicks) {
        final int target = Math.max(2, Math.min(12, maxTicks));
        final ChartModel.AxisScale scale = secondary ? spec.y2Scale : spec.yScale;
        final ChartModel.AxisFormat fmt = secondary ? spec.y2Format : spec.yFormat;
        final boolean hasForcedMin = secondary ? (spec.hasY2Min && Float.isFinite(spec.y2Min)) : (spec.hasYMin && Float.isFinite(spec.yMin));
        final boolean hasForcedMax = secondary ? (spec.hasY2Max && Float.isFinite(spec.y2Max)) : (spec.hasYMax && Float.isFinite(spec.yMax));
        final float forcedMin = secondary ? spec.y2Min : spec.yMin;
        final float forcedMax = secondary ? spec.y2Max : spec.yMax;
        final int refAxis = secondary ? ChartModel.AXIS_Y2 : ChartModel.AXIS_Y;
        final boolean isLog = scale == ChartModel.AxisScale.LOG10;
        double lo = Double.POSITIVE_INFINITY, hi = Double.NEGATIVE_INFINITY;
        final boolean isComposed = spec.kind == ChartModel.Kind.COMPOSED;
        boolean hasStacked = spec.kind == ChartModel.Kind.STACKED_BAR && !secondary;
        if (!hasStacked && isComposed) {
            for (ChartModel.Series s : spec.series) {
                if (s.secondaryAxis == secondary && s.isStackedBarInComposed()) { hasStacked = true; break; }
            }
        }
        if (hasStacked) {
            final int count = categoryCount(spec);
            for (int i = 0; i < count; i++) {
                double pos = 0.0, neg = 0.0, minPos = Double.POSITIVE_INFINITY;
                boolean anyS = false;
                for (ChartModel.Series s : spec.series) {
                    if (isComposed ? (s.secondaryAxis != secondary) : secondary) continue;
                    if (isComposed && !s.isStackedBarInComposed()) continue;
                    if (i < s.points.size()) {
                        final float y = s.points.get(i).y;
                        if (Float.isFinite(y)) {
                            anyS = true;
                            if (y > 0f) { minPos = Math.min(minPos, y); pos += y; } else if (y < 0f) neg += y;
                        }
                    }
                }
                if (anyS) {
                    if (isLog) {
                        if (pos > 0.0) {
                            lo = Math.min(lo, Double.isFinite(minPos) ? minPos * 0.5 : pos * 0.5);
                            hi = Math.max(hi, pos);
                        }
                    } else {
                        lo = Math.min(lo, neg);
                        hi = Math.max(hi, pos);
                    }
                }
            }
        }
        for (ChartModel.Series s : spec.series) {
            if (isComposed ? (s.secondaryAxis != secondary) : secondary) continue;
            if (spec.kind == ChartModel.Kind.STACKED_BAR || (isComposed && s.isStackedBarInComposed())) {
                continue;
            }
            for (ChartModel.DataPoint pt : s.points) {
                if (Float.isFinite(pt.y) && (!isLog || pt.y > 0f)) {
                    lo = Math.min(lo, pt.y);
                    hi = Math.max(hi, pt.y);
                }
            }
        }
        for (ChartModel.ReferenceLine r : spec.referenceLines) {
            if (r.axis == refAxis && Float.isFinite(r.value) && (!isLog || r.value > 0f)) {
                lo = Math.min(lo, r.value);
                hi = Math.max(hi, r.value);
            }
        }
        if (!Double.isFinite(lo) || !Double.isFinite(hi)) {
            lo = isLog ? 1.0 : 0.0;
            hi = isLog ? 10.0 : 1.0;
        }
        if (hasForcedMin) lo = forcedMin;
        if (hasForcedMax) hi = forcedMax;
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
                        formatAxisValue(val, fmt)));
            }
            if (ticks.isEmpty() || Math.abs(ticks.get(ticks.size() - 1).position - 1f) > 1e-3f) {
                ticks.add(new AxisTick(clampFiniteFloat(niceMax), 1f, formatAxisValue(niceMax, fmt)));
            }
            return new Axis(clampFiniteFloat(niceMin), clampFiniteFloat(niceMax), ChartModel.AxisScale.LOG10, ticks);
        }

        if (!hasForcedMin && lo > 0.0) lo = 0.0;
        if (Math.abs(hi - lo) < 1e-9) {
            if (hi == 0.0) {
                hi = (fmt == ChartModel.AxisFormat.PERCENT) ? 100.0 : 1.0;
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
            ticks.add(new AxisTick(clampFiniteFloat(niceMin), 0f, formatAxisValue(niceMin, fmt)));
            ticks.add(new AxisTick(clampFiniteFloat(niceMax), 1f, formatAxisValue(niceMax, fmt)));
        } else {
            final long stride = rawCount > 24L ? Math.max(1L, ((rawCount - 1L) + 22L) / 23L) : 1L;
            long lastEmitted = startIdx;
            for (long idx = startIdx; idx <= endIdx; ) {
                double val = idx * step;
                if (Math.abs(val) < step * 1e-6) val = 0.0;
                ticks.add(new AxisTick(
                        clampFiniteFloat(val),
                        (float) Math.max(0.0, Math.min(1.0, (val - niceMin) / span)),
                        formatAxisValue(val, fmt)));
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
                        formatAxisValue(val, fmt)));
            }
        }
        return new Axis(clampFiniteFloat(niceMin), clampFiniteFloat(niceMax), ChartModel.AxisScale.LINEAR, ticks);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis) {
        return computeBars(spec, plot, axis, null, 1f);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis, float density) {
        return computeBars(spec, plot, axis, null, density);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis, Axis axis2, float density) {
        final int cats = categoryCount(spec);
        final int nSeries = spec.series.size();
        if (cats == 0 || nSeries == 0) return Collections.emptyList();
        final boolean composed = spec.kind == ChartModel.Kind.COMPOSED;
        boolean hasLStack = false, hasRStack = false;
        int groupedCount = 0;
        for (int si = 0; si < nSeries; si++) {
            final ChartModel.Series s = spec.series.get(si);
            if (composed) {
                if (!s.isBarInComposed()) continue;
                if (s.isStackedBarInComposed()) {
                    if (s.secondaryAxis) hasRStack = true; else hasLStack = true;
                } else {
                    groupedCount++;
                }
            } else if (spec.kind != ChartModel.Kind.STACKED_BAR) {
                groupedCount++;
            }
        }
        final boolean stacked = spec.kind == ChartModel.Kind.STACKED_BAR;
        final int barLanes = stacked ? 1 : (groupedCount + (hasLStack ? 1 : 0) + (hasRStack ? 1 : 0));
        if (barLanes == 0) return Collections.emptyList();
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final List<BarRect> out = new ArrayList<>(cats * barLanes);
        final boolean horiz = isHorizontalBar(spec) && !composed;

        for (int ci = 0; ci < cats; ci++) {
            final float slot = (horiz ? plot.h : plot.w) / cats;
            final float pad = Math.max(2f * d, Math.min((horiz ? 10f : 12f) * d, slot * 0.16f));
            final float avail = Math.max(2f * d, slot - pad * 2f);
            final float base = (horiz ? plot.y : plot.x) + ci * slot + pad;
            if (stacked) {
                final boolean isLog = axis.scale == ChartModel.AxisScale.LOG10 || spec.yScale == ChartModel.AxisScale.LOG10;
                float posAcc = 0f, negAcc = 0f;
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (ci >= s.points.size()) continue;
                    final ChartModel.DataPoint pt = s.points.get(ci);
                    final float y = pt.y;
                    if (!Float.isFinite(y) || y == 0f || (isLog && y <= 0f)) continue;
                    final float v0 = y >= 0f ? posAcc : (negAcc + y);
                    final float v1 = y >= 0f ? (posAcc + y) : negAcc;
                    if (y >= 0f) posAcc += y; else negAcc += y;
                    final ChartModel.ColorSlot col = pt.colorSlot != null ? pt.colorSlot : s.colorSlot;
                    if (horiz) {
                        final float x0 = plot.x + axis.map(v0) * plot.w, x1 = plot.x + axis.map(v1) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(x0, x1), base, Math.max(1f * d, Math.abs(x1 - x0)), avail), col, y));
                    } else {
                        final float y0 = plot.bottom() - axis.map(v0) * plot.h, y1 = plot.bottom() - axis.map(v1) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base, Math.min(y0, y1), avail, Math.max(1f * d, Math.abs(y1 - y0))), col, y));
                    }
                }
            } else {
                final float gap = barLanes > 1 ? 2f * d : 0f;
                final float bw = Math.max(2f * d, (avail - gap * (barLanes - 1)) / barLanes);
                int lane = 0;
                if (hasLStack) {
                    final float lx = base + (lane++) * (bw + gap);
                    final boolean isLog = axis.scale == ChartModel.AxisScale.LOG10;
                    float pos = 0f, neg = 0f;
                    for (int si = 0; si < nSeries; si++) {
                        final ChartModel.Series s = spec.series.get(si);
                        if (!s.isStackedBarInComposed() || s.secondaryAxis || ci >= s.points.size()) continue;
                        final ChartModel.DataPoint pt = s.points.get(ci);
                        final float y = pt.y;
                        if (!Float.isFinite(y) || y == 0f || (isLog && y <= 0f)) continue;
                        final float v0 = y >= 0f ? pos : (neg + y), v1 = y >= 0f ? (pos + y) : neg;
                        if (y >= 0f) pos += y; else neg += y;
                        final float y0 = plot.bottom() - axis.map(v0) * plot.h, y1 = plot.bottom() - axis.map(v1) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(lx, Math.min(y0, y1), bw, Math.max(1f * d, Math.abs(y1 - y0))), pt.colorSlot != null ? pt.colorSlot : s.colorSlot, y));
                    }
                }
                if (hasRStack) {
                    final float rx = base + (lane++) * (bw + gap);
                    final Axis ax = axis2 != null ? axis2 : axis;
                    final boolean isLog = ax.scale == ChartModel.AxisScale.LOG10;
                    float pos = 0f, neg = 0f;
                    for (int si = 0; si < nSeries; si++) {
                        final ChartModel.Series s = spec.series.get(si);
                        if (!s.isStackedBarInComposed() || !s.secondaryAxis || ci >= s.points.size()) continue;
                        final ChartModel.DataPoint pt = s.points.get(ci);
                        final float y = pt.y;
                        if (!Float.isFinite(y) || y == 0f || (isLog && y <= 0f)) continue;
                        final float v0 = y >= 0f ? pos : (neg + y), v1 = y >= 0f ? (pos + y) : neg;
                        if (y >= 0f) pos += y; else neg += y;
                        final float y0 = plot.bottom() - ax.map(v0) * plot.h, y1 = plot.bottom() - ax.map(v1) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(rx, Math.min(y0, y1), bw, Math.max(1f * d, Math.abs(y1 - y0))), pt.colorSlot != null ? pt.colorSlot : s.colorSlot, y));
                    }
                }
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (composed && (!s.isBarInComposed() || s.isStackedBarInComposed())) continue;
                    final int myLane = lane++;
                    if (ci >= s.points.size()) continue;
                    final ChartModel.DataPoint pt = s.points.get(ci);
                    final float y = pt.y;
                    final Axis ax = (composed && s.secondaryAxis && axis2 != null) ? axis2 : axis;
                    final boolean isLog = ax.scale == ChartModel.AxisScale.LOG10;
                    if (!Float.isFinite(y) || (isLog && y <= 0f)) continue;
                    final float zeroFrac = isLog ? 0f : ax.map(0f);
                    final ChartModel.ColorSlot col = pt.colorSlot != null ? pt.colorSlot : s.colorSlot;
                    if (horiz) {
                        final float zx = plot.x + zeroFrac * plot.w, vx = plot.x + ax.map(y) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(zx, vx), base + myLane * (bw + gap), Math.max(y == 0f ? 0f : 1f * d, Math.abs(vx - zx)), bw), col, y));
                    } else {
                        final float zy = plot.bottom() - zeroFrac * plot.h, vy = plot.bottom() - ax.map(y) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base + myLane * (bw + gap), Math.min(zy, vy), bw, Math.max(y == 0f ? 0f : 1f * d, Math.abs(vy - zy))), col, y));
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
        return TreemapLayout.compute(spec, refW, refH);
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
        return ChartHitTest.hitTestChart(spec, width, height, x, y, density);
    }
}
