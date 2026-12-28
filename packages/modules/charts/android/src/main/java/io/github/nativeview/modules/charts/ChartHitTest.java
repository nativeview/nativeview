package io.github.nativeview.modules.charts;

import java.util.List;

/** Package-private hit-test engine across all 10 chart kinds, delegated from {@link ChartLayout}. */
final class ChartHitTest {
    private ChartHitTest() {}

    static ChartModel.Selection hitTestChart(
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
        final ChartLayout.Rect plot = ChartLayout.computePlotRect(spec, width, height, d);
        if (spec.kind == ChartModel.Kind.TREEMAP) {
            final ChartLayout.Treemap tm = ChartLayout.computeTreemap(spec, plot.w / d, plot.h / d);
            for (int i = 0; i < tm.tiles.size(); i++) {
                final ChartLayout.TreemapTileRect t = tm.tiles.get(i);
                final float tx = plot.x + t.normRect.x * plot.w;
                final float ty = plot.y + t.normRect.y * plot.h;
                final float tw = t.normRect.w * plot.w;
                final float th = t.normRect.h * plot.h;
                if (tw >= 1f && th >= 1f && x >= tx && x <= tx + tw && y >= ty && y <= ty + th
                        && t.groupIdx >= 0 && t.groupIdx <= 0xFFFF && t.itemIdx >= 0 && t.itemIdx <= 0xFFFF) {
                    return new ChartModel.Selection(t.groupIdx, t.itemIdx);
                }
            }
            return null;
        }
        if (spec.kind == ChartModel.Kind.HEATMAP) {
            final List<ChartLayout.HeatmapCellRect> cells = ChartLayout.computeHeatmap(spec, plot, d);
            for (int i = 0; i < cells.size(); i++) {
                final ChartLayout.HeatmapCellRect c = cells.get(i);
                if (x >= c.rect.x && x <= c.rect.right() && y >= c.rect.y && y <= c.rect.bottom()
                        && c.cell.row >= 0 && c.cell.row <= 0xFFFF && c.cell.col >= 0 && c.cell.col <= 0xFFFF) {
                    return new ChartModel.Selection(c.cell.row, c.cell.col);
                }
            }
            return null;
        }
        if (spec.kind == ChartModel.Kind.PIE || spec.kind == ChartModel.Kind.DONUT) {
            if (spec.series.isEmpty()) return null;
            final float cx = plot.x + plot.w * 0.5f, cy = plot.y + plot.h * 0.5f;
            final float rOut = Math.max(1f, Math.min(plot.w, plot.h) * 0.5f - 4f * d);
            final float ratio = Math.max(0f, Math.min(0.95f, spec.hasPieConfig ? spec.innerRadiusRatio : (spec.kind == ChartModel.Kind.DONUT ? 0.58f : 0f)));
            final float rIn = rOut * ratio;
            final double dist = Math.hypot(x - cx, y - cy);
            if (dist < rIn || dist > rOut) return null;
            final List<ChartModel.DataPoint> pts = spec.series.get(0).points;
            double tot = 0.0;
            int active = 0;
            for (ChartModel.DataPoint p : pts) if (Float.isFinite(p.y) && p.y > 0f) { tot += p.y; active++; }
            if (tot <= 0.0) return null;
            final double tau = Math.PI * 2.0;
            final double padRad = active > 1
                    ? Math.min(Math.max(0.0, Math.min(45.0, spec.paddingAngle)) * (Math.PI / 180.0), (tau / active) * 0.45)
                    : 0.0;
            double ang = (Math.atan2(y - cy, x - cx) + Math.PI * 0.5) % tau;
            if (ang < 0.0) ang += tau;
            double acc = 0.0;
            for (int i = 0; i < pts.size(); i++) {
                final float v = pts.get(i).y;
                if (!Float.isFinite(v) || v <= 0f) continue;
                final double sw = (v / tot) * tau;
                final double hp = Math.min(padRad * 0.5, sw * 0.35);
                if (ang >= acc + hp && ang <= acc + sw - hp) return new ChartModel.Selection(0, i);
                acc += sw;
            }
            return null;
        }
        if (spec.series.isEmpty()) return null;
        final int cats = ChartLayout.categoryCount(spec);
        if (cats <= 0) return null;
        final ChartLayout.Axis axis = ChartLayout.computeValueAxisFor(spec, false, 5);
        boolean hasY2 = false;
        for (ChartModel.Series s : spec.series) if (s.secondaryAxis) { hasY2 = true; break; }
        final ChartLayout.Axis axis2 = hasY2 ? ChartLayout.computeValueAxisFor(spec, true, 5) : null;
        final boolean composed = spec.kind == ChartModel.Kind.COMPOSED;

        if (composed) {
            final ChartModel.Selection nearLine = findLineHit(spec, plot, axis, axis2, cats, d, x, y, 14f * d, true);
            if (nearLine != null) return nearLine;
            final ChartModel.Selection bar = findBarHit(spec, plot, axis, axis2, cats, d, x, y);
            if (bar != null) return bar;
            return findLineHit(spec, plot, axis, axis2, cats, d, x, y, -1f, true);
        }
        if (spec.kind == ChartModel.Kind.BAR || spec.kind == ChartModel.Kind.STACKED_BAR) {
            return findBarHit(spec, plot, axis, axis2, cats, d, x, y);
        }
        return findLineHit(spec, plot, axis, axis2, cats, d, x, y, -1f, false);
    }

    private static ChartModel.Selection findBarHit(
            ChartModel.Spec spec, ChartLayout.Rect plot, ChartLayout.Axis axis, ChartLayout.Axis axis2,
            int cats, float d, float x, float y) {
        final List<ChartLayout.BarRect> bars = ChartLayout.computeBars(spec, plot, axis, axis2, d);
        for (int bi = bars.size() - 1; bi >= 0; bi--) {
            final ChartLayout.BarRect b = bars.get(bi);
            if (b.rect.w > 0f && b.rect.h > 0f && x >= b.rect.x && x <= b.rect.right() && y >= b.rect.y && y <= b.rect.bottom()) {
                return new ChartModel.Selection(b.seriesIdx, b.pointIdx);
            }
        }
        if (bars.isEmpty() || x < plot.x || x > plot.right() || y < plot.y || y > plot.bottom()) return null;
        final boolean horiz = ChartLayout.isHorizontalBar(spec);
        final int cat = Math.max(0, Math.min(cats - 1, (int) Math.floor((horiz ? (y - plot.y) / plot.h : (x - plot.x) / plot.w) * cats)));
        float bestD2 = Float.POSITIVE_INFINITY;
        ChartModel.Selection best = null;
        for (int bi = 0; bi < bars.size(); bi++) {
            final ChartLayout.BarRect b = bars.get(bi);
            if (b.pointIdx != cat || b.rect.w <= 0f || b.rect.h <= 0f) continue;
            final float cx = b.rect.x + b.rect.w * 0.5f, cy = b.rect.y + b.rect.h * 0.5f;
            final float d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
            if (d2 < bestD2) { bestD2 = d2; best = new ChartModel.Selection(b.seriesIdx, b.pointIdx); }
        }
        return best;
    }

    private static ChartModel.Selection findLineHit(
            ChartModel.Spec spec, ChartLayout.Rect plot, ChartLayout.Axis axis, ChartLayout.Axis axis2,
            int cats, float d, float x, float y, float maxDist, boolean composed) {
        final float margin = 6f * d;
        if (x < plot.x - margin || x > plot.right() + margin || y < plot.y - margin || y > plot.bottom() + margin) return null;
        boolean hasBars = false;
        if (composed) {
            for (ChartModel.Series s : spec.series) if (s.isBarInComposed()) { hasBars = true; break; }
        }
        float bestDx = Float.POSITIVE_INFINITY, bestD2 = Float.POSITIVE_INFINITY;
        ChartModel.Selection best = null;
        for (int si = 0; si < spec.series.size(); si++) {
            final ChartModel.Series s = spec.series.get(si);
            if (composed && s.isBarInComposed()) continue;
            final ChartLayout.Axis ax = (composed && s.secondaryAxis && axis2 != null) ? axis2 : axis;
            final boolean isLog = ax.scale == ChartModel.AxisScale.LOG10;
            final int cnt = Math.max(cats, s.points.size());
            for (int pi = 0; pi < s.points.size(); pi++) {
                final float yv = s.points.get(pi).y;
                if (!Float.isFinite(yv) || (isLog && yv <= 0f)) continue;
                final float px = hasBars ? (plot.x + (pi + 0.5f) * (plot.w / cats)) : ChartLayout.lineXAt(pi, cnt, plot);
                final float py = plot.bottom() - ax.map(yv) * plot.h;
                final float dx = Math.abs(x - px), dy = Math.abs(y - py), d2 = dx * dx + dy * dy;
                if (maxDist > 0f && d2 > maxDist * maxDist) continue;
                final boolean better = maxDist > 0f ? (d2 < bestD2) : (dx + 1e-3f < bestDx || (Math.abs(dx - bestDx) <= 1e-3f && d2 < bestD2));
                if (better) { bestDx = dx; bestD2 = d2; best = new ChartModel.Selection(si, pi); }
            }
        }
        return best;
    }
}
