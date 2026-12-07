package io.github.nativeview.modules.charts;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

/**
 * Package-private Bruls–Huizing–van Wijk squarified treemap layout engine for {@link ChartLayout}.
 */
final class TreemapLayout {
    private TreemapLayout() {}

    static ChartLayout.Treemap compute(ChartModel.Spec spec, float refW, float refH) {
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
        if (entries.isEmpty()) return new ChartLayout.Treemap(Collections.emptyList(), Collections.emptyList());
        entries.sort(Comparator.comparingDouble((GroupEntry e) -> -e.total).thenComparingInt(e -> e.groupIdx));
        final double[] gWeights = new double[entries.size()];
        for (int i = 0; i < entries.size(); i++) gWeights[i] = entries.get(i).total;
        final ChartLayout.Rect[] gRects = squarify(gWeights, new ChartLayout.Rect(0f, 0f, 1f, 1f), wPx, hPx);

        final float gGapX = Math.min(3f / wPx, 0.02f), gGapY = Math.min(3f / hPx, 0.02f);
        final float tGapX = Math.min(1.5f / wPx, 0.01f), tGapY = Math.min(1.5f / hPx, 0.01f);
        final float hdrH = Math.min(22f / hPx, 0.18f);
        final List<ChartLayout.TreemapGroupRect> outGroups = new ArrayList<>(entries.size());
        final List<ChartLayout.TreemapTileRect> outTiles = new ArrayList<>();

        for (int i = 0; i < entries.size(); i++) {
            final GroupEntry ge = entries.get(i);
            final ChartLayout.Rect r = entries.size() > 1 ? gRects[i].inset(gGapX, gGapY) : gRects[i];
            final boolean showHeader = !ge.group.label.isEmpty() && r.w * wPx >= 54f && r.h * hPx >= 44f;
            final ChartLayout.Rect content;
            if (showHeader) {
                final float hh = Math.min(hdrH, r.h * 0.35f);
                content = new ChartLayout.Rect(r.x, r.y + hh, r.w, Math.max(0f, r.h - hh)).inset(tGapX, tGapY);
            } else {
                content = r.inset(tGapX, tGapY);
            }
            ge.items.sort(Comparator.comparingDouble((ItemEntry e) -> -e.eff).thenComparingInt(e -> e.itemIdx));
            final double[] tWeights = new double[ge.items.size()];
            for (int k = 0; k < ge.items.size(); k++) tWeights[k] = ge.items.get(k).eff;
            final ChartLayout.Rect[] tRects = squarify(tWeights, content, wPx, hPx);
            for (int k = 0; k < ge.items.size(); k++) {
                final ChartLayout.Rect tr = tRects[k].inset(tGapX, tGapY);
                final ItemEntry ie = ge.items.get(k);
                final boolean showLbl = tr.w * wPx >= 46f && tr.h * hPx >= 22f;
                final boolean showDet = showLbl && !ie.item.detail.isEmpty() && tr.w * wPx >= 68f && tr.h * hPx >= 40f;
                outTiles.add(new ChartLayout.TreemapTileRect(ge.groupIdx, ie.itemIdx, tr, ie.item, showLbl, showDet));
            }
            outGroups.add(new ChartLayout.TreemapGroupRect(ge.groupIdx, r, ge.group, showHeader));
        }
        return new ChartLayout.Treemap(outGroups, outTiles);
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

    private static ChartLayout.Rect[] squarify(double[] weights, ChartLayout.Rect bounds, float wPx, float hPx) {
        final int n = weights.length;
        final ChartLayout.Rect[] out = new ChartLayout.Rect[n];
        for (int i = 0; i < n; i++) out[i] = new ChartLayout.Rect(0f, 0f, 0f, 0f);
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
                    out[k] = new ChartLayout.Rect((float) (rx / wPx), (float) (cy / hPx), (float) (colW / wPx), (float) (ch / hPx));
                    cy += ch;
                }
                rx += colW; rw = Math.max(0.0, rw - colW);
            } else {
                final double rowH = Math.min(rowSum / rw, rh);
                double cx = rx;
                for (int k = i; k < rowEnd; k++) {
                    final double cw = rowH > 1e-9 ? Math.min(areas[k] / rowH, rx + rw - cx) : 0.0;
                    out[k] = new ChartLayout.Rect((float) (cx / wPx), (float) (ry / hPx), (float) (cw / wPx), (float) (rowH / hPx));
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
