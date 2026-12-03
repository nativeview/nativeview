package dev.nve.modules.charts;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;

/**
 * Pure-JVM deterministic chart geometry engine matching {@code nve_charts::{axes, geometry, treemap}}.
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

    public static String formatAxisValue(double value, ChartModel.AxisFormat fmt) {
        if (!Double.isFinite(value)) return "0";
        final double v = Math.abs(value) < 1e-9 ? 0.0 : value;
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
                if (av >= 1_000_000.0) return compactDecimal(v / 1_000_000.0, 1) + "M";
                if (av >= 10_000.0) return compactDecimal(v / 1_000.0, 1) + "k";
                return compactDecimal(v, 2);
            }
        }
    }

    private static String compactDecimal(double value, int maxDecimals) {
        final double v = Math.abs(value) < 1e-9 ? 0.0 : value;
        if (maxDecimals == 0 || Math.abs(v - Math.rint(v)) < 1e-6) {
            return Long.toString(Math.round(v));
        }
        String s = String.format(Locale.ROOT, "%." + maxDecimals + "f", v);
        int end = s.length();
        while (end > 0 && s.charAt(end - 1) == '0') end--;
        if (end > 0 && s.charAt(end - 1) == '.') end--;
        return s.substring(0, end);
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
        final float w = (Float.isFinite(width) && width > 1f) ? width : 640f;
        final float h = (Float.isFinite(height) && height > 1f) ? height : 320f;
        if (spec.kind == ChartModel.Kind.SPARKLINE) {
            final float pad = Math.min(2f, Math.min(w * 0.1f, h * 0.1f));
            return new Rect(pad, pad, Math.max(1f, w - pad * 2f), Math.max(1f, h - pad * 2f));
        }
        final boolean isCart = spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR
                || spec.kind == ChartModel.Kind.LINE || spec.kind == ChartModel.Kind.AREA;
        final float top = (spec.showLegend && !spec.series.isEmpty() && isCart) ? 28f : 12f;
        final float left, right, bottom;
        if (spec.kind == ChartModel.Kind.TREEMAP) {
            left = 4f; right = 4f; bottom = 4f;
        } else if (spec.kind == ChartModel.Kind.HEATMAP) {
            left = spec.yLabels.isEmpty() ? 12f : 72f;
            right = 12f;
            bottom = spec.xLabels.isEmpty() ? 12f : 26f;
        } else if ((spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR) && spec.horizontal) {
            left = spec.showAxes ? (spec.xLabels.isEmpty() ? 44f : 84f) : 12f;
            right = 20f;
            bottom = spec.showAxes ? 26f : 10f;
        } else {
            left = spec.showAxes ? 54f : 10f;
            right = 16f;
            bottom = spec.showAxes ? (spec.xTitle.isEmpty() ? 28f : 40f) : 10f;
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
        float lo = Float.POSITIVE_INFINITY, hi = Float.NEGATIVE_INFINITY;
        if (spec.kind == ChartModel.Kind.STACKED_BAR) {
            final int count = categoryCount(spec);
            for (int i = 0; i < count; i++) {
                float pos = 0f, neg = 0f;
                for (ChartModel.Series s : spec.series) {
                    if (i < s.points.size()) {
                        final float y = s.points.get(i).y;
                        if (Float.isFinite(y)) { if (y >= 0f) pos += y; else neg += y; }
                    }
                }
                lo = Math.min(lo, neg);
                hi = Math.max(hi, pos);
            }
        } else {
            for (ChartModel.Series s : spec.series) {
                for (ChartModel.DataPoint pt : s.points) {
                    if (Float.isFinite(pt.y)) { lo = Math.min(lo, pt.y); hi = Math.max(hi, pt.y); }
                }
            }
        }
        for (ChartModel.ReferenceLine r : spec.referenceLines) {
            if (r.axis == ChartModel.AXIS_Y && Float.isFinite(r.value)) {
                lo = Math.min(lo, r.value);
                hi = Math.max(hi, r.value);
            }
        }
        if (!Float.isFinite(lo) || !Float.isFinite(hi)) { lo = 0f; hi = 1f; }
        if (spec.hasYMin && Float.isFinite(spec.yMin)) lo = spec.yMin;
        else if (spec.yScale == ChartModel.AxisScale.LINEAR && lo > 0f) lo = 0f;
        if (spec.hasYMax && Float.isFinite(spec.yMax)) hi = spec.yMax;
        if (hi < lo) { final float t = lo; lo = hi; hi = t; }

        if (spec.yScale == ChartModel.AxisScale.LOG10) {
            final int expLo = (int) Math.floor(Math.log10(Math.max(lo, 1.0)));
            final int expHi = Math.max(expLo + 1, (int) Math.ceil(Math.log10(Math.max(hi, Math.max(lo, 1.0) * 10.0))));
            final double niceMin = Math.pow(10.0, expLo), niceMax = Math.pow(10.0, expHi);
            final double span = Math.max(1.0, expHi - expLo);
            final List<AxisTick> ticks = new ArrayList<>();
            for (int e = expLo; e <= expHi; e++) {
                final double val = Math.pow(10.0, e);
                ticks.add(new AxisTick((float) val, (float) ((e - expLo) / span), formatAxisValue(val, spec.yFormat)));
            }
            return new Axis((float) niceMin, (float) niceMax, ChartModel.AxisScale.LOG10, ticks);
        }

        if (Math.abs(hi - lo) < 1e-9f) hi = (hi == 0f) ? (spec.yFormat == ChartModel.AxisFormat.PERCENT ? 100f : 1f) : hi * 1.2f;
        final double niceRange = niceNumber((double) hi - (double) lo, false);
        final double step = Math.max(1e-9, niceNumber(niceRange / (target - 1), true));
        final double niceMin = spec.hasYMin ? lo : Math.floor(lo / step) * step;
        final double niceMax = spec.hasYMax ? hi : Math.ceil(hi / step) * step;
        final double span = Math.max(1e-9, niceMax - niceMin);
        final long startIdx = (long) Math.ceil(niceMin / step);
        final long endIdx = (long) Math.floor(niceMax / step);
        final int count = (int) Math.max(0, Math.min(24, endIdx - startIdx + 1));
        final List<AxisTick> ticks = new ArrayList<>();
        if (count <= 1) {
            ticks.add(new AxisTick((float) niceMin, 0f, formatAxisValue(niceMin, spec.yFormat)));
            ticks.add(new AxisTick((float) niceMax, 1f, formatAxisValue(niceMax, spec.yFormat)));
        } else {
            for (int i = 0; i < count; i++) {
                double val = (startIdx + i) * step;
                if (Math.abs(val) < step * 1e-6) val = 0.0;
                ticks.add(new AxisTick((float) val, (float) Math.max(0.0, Math.min(1.0, (val - niceMin) / span)), formatAxisValue(val, spec.yFormat)));
            }
        }
        return new Axis((float) niceMin, (float) niceMax, ChartModel.AxisScale.LINEAR, ticks);
    }

    public static List<BarRect> computeBars(ChartModel.Spec spec, Rect plot, Axis axis) {
        final int cats = categoryCount(spec);
        final int nSeries = spec.series.size();
        if (cats == 0 || nSeries == 0) return Collections.emptyList();
        final List<BarRect> out = new ArrayList<>(cats * nSeries);
        final boolean stacked = spec.kind == ChartModel.Kind.STACKED_BAR;
        final float zeroFrac = axis.map(0f);

        for (int ci = 0; ci < cats; ci++) {
            final float slot = (spec.horizontal ? plot.h : plot.w) / cats;
            final float pad = Math.max(2f, Math.min(spec.horizontal ? 10f : 12f, slot * 0.16f));
            final float avail = Math.max(2f, slot - pad * 2f);
            final float base = (spec.horizontal ? plot.y : plot.x) + ci * slot + pad;
            if (stacked) {
                float posAcc = 0f, negAcc = 0f;
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (ci >= s.points.size()) continue;
                    final float y = s.points.get(ci).y;
                    if (!Float.isFinite(y) || y == 0f) continue;
                    final float v0 = y >= 0f ? posAcc : (negAcc + y);
                    final float v1 = y >= 0f ? (posAcc + y) : negAcc;
                    if (y >= 0f) posAcc += y; else negAcc += y;
                    if (spec.horizontal) {
                        final float x0 = plot.x + axis.map(v0) * plot.w, x1 = plot.x + axis.map(v1) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(x0, x1), base, Math.max(1f, Math.abs(x1 - x0)), avail), s.colorSlot, y));
                    } else {
                        final float y0 = plot.bottom() - axis.map(v0) * plot.h, y1 = plot.bottom() - axis.map(v1) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base, Math.min(y0, y1), avail, Math.max(1f, Math.abs(y1 - y0))), s.colorSlot, y));
                    }
                }
            } else {
                final float gap = nSeries > 1 ? 2f : 0f;
                final float bw = Math.max(2f, (avail - gap * (nSeries - 1)) / nSeries);
                for (int si = 0; si < nSeries; si++) {
                    final ChartModel.Series s = spec.series.get(si);
                    if (ci >= s.points.size()) continue;
                    final float y = s.points.get(ci).y;
                    if (!Float.isFinite(y)) continue;
                    if (spec.horizontal) {
                        final float zx = plot.x + zeroFrac * plot.w, vx = plot.x + axis.map(y) * plot.w;
                        out.add(new BarRect(si, ci, new Rect(Math.min(zx, vx), base + si * (bw + gap), Math.max(y == 0f ? 0f : 1f, Math.abs(vx - zx)), bw), s.colorSlot, y));
                    } else {
                        final float zy = plot.bottom() - zeroFrac * plot.h, vy = plot.bottom() - axis.map(y) * plot.h;
                        out.add(new BarRect(si, ci, new Rect(base + si * (bw + gap), Math.min(zy, vy), bw, Math.max(y == 0f ? 0f : 1f, Math.abs(vy - zy))), s.colorSlot, y));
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
        int rows = spec.yLabels.size(), cols = spec.xLabels.size();
        for (ChartModel.HeatmapCell c : spec.heatmapCells) {
            rows = Math.max(rows, c.row + 1);
            cols = Math.max(cols, c.col + 1);
        }
        if (rows == 0 || cols == 0) return Collections.emptyList();
        final float gap = 2f;
        final float cw = Math.max(2f, (plot.w - gap * (cols - 1)) / cols);
        final float ch = Math.max(2f, (plot.h - gap * (rows - 1)) / rows);
        final List<HeatmapCellRect> out = new ArrayList<>(spec.heatmapCells.size());
        for (ChartModel.HeatmapCell c : spec.heatmapCells) {
            out.add(new HeatmapCellRect(new Rect(plot.x + c.col * (cw + gap), plot.y + c.row * (ch + gap), cw, ch), c));
        }
        return out;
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
