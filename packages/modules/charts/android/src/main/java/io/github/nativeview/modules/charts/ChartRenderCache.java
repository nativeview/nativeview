package io.github.nativeview.modules.charts;

import android.graphics.DashPathEffect;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import java.util.Collections;
import java.util.List;

/**
 * Reusable scratch buffers and layout cache keyed by {@code (spec, width, height, density)} so
 * steady-state {@link ChartCanvasView#onDraw} and selection-only repaints perform zero layout
 * recomputations or heap allocations.
 */
final class ChartRenderCache {
    static final DashPathEffect DEFAULT_DASH = new DashPathEffect(new float[] {6f, 4f}, 0f);
    private static final int[] EMPTY_INTS = new int[0];
    private static final String[] EMPTY_STRINGS = new String[0];

    static final class DrawScratch {
        final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        final Path linePath = new Path();
        final Path areaPath = new Path();
        final RectF rectF = new RectF();
        final RectF innerRectF = new RectF();
        float[] cubicX = new float[0];
        float[] cubicY = new float[0];
        float[] cubicH = new float[0];
        float[] cubicSl = new float[0];
        float[] cubicM = new float[0];
        private float dashDensity = 1f;
        private DashPathEffect dashEffect = DEFAULT_DASH;

        void ensureCubicScratch(int n) {
            if (cubicX.length < n) {
                cubicX = new float[n];
                cubicY = new float[n];
                cubicH = new float[n];
                cubicSl = new float[n];
                cubicM = new float[n];
            }
        }

        DashPathEffect dashEffect(float d) {
            if (d == 1f) return DEFAULT_DASH;
            if (dashDensity != d) {
                dashDensity = d;
                dashEffect = new DashPathEffect(new float[] {6f * d, 4f * d}, 0f);
            }
            return dashEffect;
        }
    }

    final ChartModel.Spec spec;
    final float width, height, density;
    final ChartLayout.Rect plot;
    final boolean hasLegend, horizBars;
    final int categories;
    final ChartLayout.Axis axis;
    final ChartLayout.Axis axis2;
    final List<ChartLayout.BarRect> bars;
    final ChartLayout.Treemap treemap;
    final List<ChartLayout.HeatmapCellRect> heatmap;
    final int[] xTickIndices, hmXTickIndices;
    final int hmRows, hmCols;
    final float hmCellW, hmCellH, hmGap;
    final String[] legendLabels, horizBarLabels;
    final String[] treemapGroupLabels, treemapTileLabels, treemapTileDetails;
    final String[] heatmapXLabels, heatmapYLabels, heatmapCellLabels;

    private ChartRenderCache(
            ChartModel.Spec spec, float width, float height, float density, ChartLayout.Rect plot,
            boolean hasLegend, boolean horizBars, int categories, ChartLayout.Axis axis, ChartLayout.Axis axis2,
            List<ChartLayout.BarRect> bars, ChartLayout.Treemap treemap,
            List<ChartLayout.HeatmapCellRect> heatmap, int[] xTickIndices, int[] hmXTickIndices,
            int hmRows, int hmCols, float hmCellW, float hmCellH, float hmGap,
            String[] legendLabels, String[] horizBarLabels,
            String[] treemapGroupLabels, String[] treemapTileLabels, String[] treemapTileDetails,
            String[] heatmapXLabels, String[] heatmapYLabels, String[] heatmapCellLabels) {
        this.spec = spec; this.width = width; this.height = height; this.density = density;
        this.plot = plot; this.hasLegend = hasLegend; this.horizBars = horizBars;
        this.categories = categories; this.axis = axis; this.axis2 = axis2; this.bars = bars;
        this.treemap = treemap; this.heatmap = heatmap;
        this.xTickIndices = xTickIndices; this.hmXTickIndices = hmXTickIndices;
        this.hmRows = hmRows; this.hmCols = hmCols;
        this.hmCellW = hmCellW; this.hmCellH = hmCellH; this.hmGap = hmGap;
        this.legendLabels = legendLabels; this.horizBarLabels = horizBarLabels;
        this.treemapGroupLabels = treemapGroupLabels;
        this.treemapTileLabels = treemapTileLabels;
        this.treemapTileDetails = treemapTileDetails;
        this.heatmapXLabels = heatmapXLabels;
        this.heatmapYLabels = heatmapYLabels;
        this.heatmapCellLabels = heatmapCellLabels;
    }

    static ChartRenderCache compute(ChartModel.Spec spec, float width, float height, float d) {
        final ChartLayout.Rect plot = ChartLayout.computePlotRect(spec, width, height, d);
        final boolean isCart = ChartLayout.isCartesian(spec);
        final boolean isPolar = spec.kind == ChartModel.Kind.PIE || spec.kind == ChartModel.Kind.DONUT;
        final boolean hasLegend = spec.showLegend && !spec.series.isEmpty() && (isCart || isPolar);
        final boolean horizBars = ChartLayout.isHorizontalBar(spec);
        final int cats = ChartLayout.categoryCount(spec);

        final String[] legendLabels;
        if (hasLegend && isPolar) {
            final List<ChartModel.DataPoint> pts = spec.series.get(0).points;
            legendLabels = new String[pts.size()];
            for (int i = 0; i < pts.size(); i++) {
                final String lbl = pts.get(i).label;
                legendLabels[i] = !lbl.isEmpty() ? lbl : (i < spec.xLabels.size() ? spec.xLabels.get(i) : "");
            }
        } else if (hasLegend) {
            legendLabels = new String[spec.series.size()];
            for (int i = 0; i < spec.series.size(); i++) {
                legendLabels[i] = spec.series.get(i).name;
            }
        } else {
            legendLabels = EMPTY_STRINGS;
        }

        ChartLayout.Axis axis = null;
        ChartLayout.Axis axis2 = null;
        List<ChartLayout.BarRect> bars = Collections.emptyList();
        ChartLayout.Treemap treemap = null;
        List<ChartLayout.HeatmapCellRect> heatmap = Collections.emptyList();
        int[] xTicks = EMPTY_INTS;
        int[] hmXTicks = EMPTY_INTS;
        int hmRows = 0, hmCols = 0;
        float hmCellW = 0f, hmCellH = 0f, hmGap = 2f * d;
        String[] horizBarLabels = EMPTY_STRINGS;
        String[] tmGroupLabels = EMPTY_STRINGS, tmTileLabels = EMPTY_STRINGS, tmTileDetails = EMPTY_STRINGS;
        String[] hmXLabels = EMPTY_STRINGS, hmYLabels = EMPTY_STRINGS, hmCellLabels = EMPTY_STRINGS;

        if (spec.kind == ChartModel.Kind.TREEMAP) {
            treemap = ChartLayout.computeTreemap(spec, plot.w / d, plot.h / d);
            tmGroupLabels = new String[treemap.groups.size()];
            for (int i = 0; i < treemap.groups.size(); i++) {
                final ChartLayout.TreemapGroupRect g = treemap.groups.get(i);
                final int maxC = Math.max(1, (int) Math.floor((g.normRect.w * plot.w - 12f * d) / (6.5f * d)));
                tmGroupLabels[i] = ChartLayout.truncateLabel(g.group.label, maxC);
            }
            tmTileLabels = new String[treemap.tiles.size()];
            tmTileDetails = new String[treemap.tiles.size()];
            for (int i = 0; i < treemap.tiles.size(); i++) {
                final ChartLayout.TreemapTileRect t = treemap.tiles.get(i);
                final int maxC = Math.max(1, (int) Math.floor((t.normRect.w * plot.w - 8f * d) / (6.5f * d)));
                tmTileLabels[i] = ChartLayout.truncateLabel(t.item.label, maxC);
                tmTileDetails[i] = ChartLayout.truncateLabel(t.item.detail, maxC);
            }
        } else if (spec.kind == ChartModel.Kind.HEATMAP) {
            hmRows = spec.yLabels.size();
            hmCols = spec.xLabels.size();
            for (ChartModel.HeatmapCell c : spec.heatmapCells) {
                hmRows = Math.max(hmRows, c.row + 1);
                hmCols = Math.max(hmCols, c.col + 1);
            }
            heatmap = ChartLayout.computeHeatmap(spec, plot, d);
            if (hmRows > 0 && hmCols > 0) {
                hmCellW = Math.max(2f * d, (plot.w - hmGap * (hmCols - 1)) / hmCols);
                hmCellH = Math.max(2f * d, (plot.h - hmGap * (hmRows - 1)) / hmRows);
                final int yCount = Math.min(hmRows, spec.yLabels.size());
                hmYLabels = new String[yCount];
                for (int ri = 0; ri < yCount; ri++) {
                    hmYLabels[ri] = ChartLayout.truncateLabel(spec.yLabels.get(ri), 10);
                }
                final int xCount = Math.min(hmCols, spec.xLabels.size());
                hmXLabels = new String[xCount];
                for (int ci = 0; ci < xCount; ci++) {
                    hmXLabels[ci] = ChartLayout.truncateLabel(spec.xLabels.get(ci), 8);
                }
                hmXTicks = ChartLayout.selectXTickIndices(xCount, plot.w, 44f * d);
            }
            hmCellLabels = new String[heatmap.size()];
            for (int i = 0; i < heatmap.size(); i++) {
                final ChartLayout.HeatmapCellRect c = heatmap.get(i);
                if (!c.cell.label.isEmpty() && c.rect.w >= 16f * d && c.rect.h >= 12f * d) {
                    final int maxC = Math.max(1, (int) Math.floor((c.rect.w - 6f * d) / (6f * d)));
                    hmCellLabels[i] = ChartLayout.truncateLabel(c.cell.label, maxC);
                } else {
                    hmCellLabels[i] = "";
                }
            }
        } else {
            axis = ChartLayout.computeValueAxisFor(spec, false, 5);
            if (spec.hasSecondaryYAxis()) {
                axis2 = ChartLayout.computeValueAxisFor(spec, true, 5);
            }
            if (spec.kind == ChartModel.Kind.BAR
                    || spec.kind == ChartModel.Kind.STACKED_BAR
                    || spec.kind == ChartModel.Kind.COMPOSED) {
                bars = ChartLayout.computeBars(spec, plot, axis, axis2, d);
            }
            if (horizBars && !spec.xLabels.isEmpty()) {
                final int n = Math.min(cats, spec.xLabels.size());
                horizBarLabels = new String[n];
                for (int i = 0; i < n; i++) {
                    horizBarLabels[i] = ChartLayout.truncateLabel(spec.xLabels.get(i), 12);
                }
            } else if (!horizBars && !spec.xLabels.isEmpty()) {
                xTicks = ChartLayout.selectXTickIndices(spec.xLabels.size(), plot.w, 64f * d);
            }
        }

        return new ChartRenderCache(
                spec, width, height, d, plot, hasLegend, horizBars, cats, axis, axis2, bars, treemap, heatmap,
                xTicks, hmXTicks, hmRows, hmCols, hmCellW, hmCellH, hmGap,
                legendLabels, horizBarLabels, tmGroupLabels, tmTileLabels, tmTileDetails,
                hmXLabels, hmYLabels, hmCellLabels);
    }
}
