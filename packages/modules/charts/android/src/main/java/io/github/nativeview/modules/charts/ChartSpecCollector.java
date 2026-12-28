package io.github.nativeview.modules.charts;

import io.github.nativeview.modules.charts.generated.NvChartSpec;
import java.util.ArrayList;
import java.util.List;

/**
 * Package-private streaming {@link NvChartSpec.Sink} accumulator used by {@link ChartModel.Spec#decode}.
 */
final class ChartSpecCollector implements NvChartSpec.Sink {
    private static final class MutableSeries {
        String name = "";
        ChartModel.ColorSlot colorSlot;
        boolean areaFill, dashed, smooth, secondaryAxis;
        int seriesKind;
        final List<ChartModel.DataPoint> points = new ArrayList<>();
        MutableSeries(ChartModel.ColorSlot colorSlot) { this.colorSlot = colorSlot; }
    }

    private static final class MutableGroup {
        String label = "";
        ChartModel.ColorSlot colorSlot;
        final List<ChartModel.TreemapItem> items = new ArrayList<>();
        MutableGroup(ChartModel.ColorSlot colorSlot) { this.colorSlot = colorSlot; }
    }

    boolean failed;
    long contentHash;
    ChartModel.Kind kind = ChartModel.Kind.BAR;
    boolean horizontal, showGrid, showAxes, showLegend, hasYMin, hasYMax;
    boolean hasY2Min, hasY2Max, hasPieConfig;
    ChartModel.AxisScale yScale = ChartModel.AxisScale.LINEAR, y2Scale = ChartModel.AxisScale.LINEAR;
    ChartModel.AxisFormat yFormat = ChartModel.AxisFormat.AUTO, y2Format = ChartModel.AxisFormat.AUTO;
    ChartModel.TreemapWeighting weighting = ChartModel.TreemapWeighting.SQRT;
    float yMin, yMax, y2Min, y2Max, innerRadiusRatio, paddingAngle;
    String xTitle = "", yTitle = "", y2Title = "", centerMetric = "", centerLabel = "";
    final List<String> xLabels = new ArrayList<>();
    final List<String> yLabels = new ArrayList<>();
    final List<MutableSeries> series = new ArrayList<>();
    final List<ChartModel.ReferenceLine> referenceLines = new ArrayList<>();
    final List<MutableGroup> groups = new ArrayList<>();
    final List<ChartModel.HeatmapCell> heatmapCells = new ArrayList<>();

    private static <E extends Enum<E>> E enumFromWire(E[] all, int raw) {
        return (raw >= 0 && raw < all.length) ? all[raw] : null;
    }

    @Override
    public void onHeader(int hashLo, int hashHi, int rawKind, int flags, int rawScale, int rawFmt, int rawW, float yMin, float yMax) {
        final ChartModel.Kind k = enumFromWire(ChartModel.Kind.values(), rawKind);
        final ChartModel.AxisScale s = enumFromWire(ChartModel.AxisScale.values(), rawScale);
        final ChartModel.AxisFormat f = enumFromWire(ChartModel.AxisFormat.values(), rawFmt);
        final ChartModel.TreemapWeighting w = enumFromWire(ChartModel.TreemapWeighting.values(), rawW);
        if (k == null || s == null || f == null || w == null || (flags & ~ChartModel.ALL_CHART_FLAGS) != 0) {
            failed = true;
            return;
        }
        this.contentHash = (hashLo & 0xFFFF_FFFFL) | ((long) hashHi << 32);
        this.kind = k;
        this.horizontal = (flags & ChartModel.FLAG_HORIZONTAL) != 0;
        this.showGrid = (flags & ChartModel.FLAG_SHOW_GRID) != 0;
        this.showAxes = (flags & ChartModel.FLAG_SHOW_AXES) != 0;
        this.showLegend = (flags & ChartModel.FLAG_SHOW_LEGEND) != 0;
        this.hasYMin = (flags & ChartModel.FLAG_HAS_Y_MIN) != 0;
        this.hasYMax = (flags & ChartModel.FLAG_HAS_Y_MAX) != 0;
        this.hasY2Min = (flags & ChartModel.FLAG_HAS_Y2_MIN) != 0;
        this.hasY2Max = (flags & ChartModel.FLAG_HAS_Y2_MAX) != 0;
        this.yScale = s;
        this.yFormat = f;
        this.weighting = w;
        this.yMin = yMin;
        this.yMax = yMax;
    }

    @Override
    public void onAxisLabel(int axis, int idx, String label) {
        if (failed) return;
        if (axis < 0 || axis > ChartModel.AXIS_CENTER_LABEL || idx < 0 || idx >= ChartModel.MAX_AXIS_LABELS) { failed = true; return; }
        switch (axis) {
            case ChartModel.AXIS_X: setIndexed(xLabels, idx, label); break;
            case ChartModel.AXIS_Y: setIndexed(yLabels, idx, label); break;
            case ChartModel.AXIS_X_TITLE: xTitle = label; break;
            case ChartModel.AXIS_Y_TITLE: yTitle = label; break;
            case ChartModel.AXIS_Y2_TITLE: y2Title = label; break;
            case ChartModel.AXIS_CENTER_METRIC: centerMetric = label; break;
            case ChartModel.AXIS_CENTER_LABEL: centerLabel = label; break;
            default: break;
        }
    }

    @Override
    public void onSeriesMeta(int seriesIdx, int colorSlot, int flags, String name) {
        if (failed) return;
        if (seriesIdx < 0 || seriesIdx >= ChartModel.MAX_CHART_SERIES
                || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT
                || (flags & ~ChartModel.ALL_SERIES_FLAGS) != 0
                || ((flags >>> 4) & 0x7) > 4) {
            failed = true;
            return;
        }
        final MutableSeries s = ensureSeries(seriesIdx);
        s.name = name;
        s.colorSlot = ChartModel.ColorSlot.fromWire(colorSlot);
        s.areaFill = (flags & ChartModel.SERIES_FLAG_AREA_FILL) != 0;
        s.dashed = (flags & ChartModel.SERIES_FLAG_DASHED) != 0;
        s.smooth = (flags & ChartModel.SERIES_FLAG_SMOOTH) != 0;
        s.secondaryAxis = (flags & ChartModel.SERIES_FLAG_SECONDARY_AXIS) != 0;
        s.seriesKind = (flags >>> 4) & 0x7;
    }

    @Override
    public void onDataPoint(int seriesIdx, float x, float y, String label) {
        if (failed) return;
        if (seriesIdx < 0 || seriesIdx >= ChartModel.MAX_CHART_SERIES) {
            failed = true;
            return;
        }
        ensureSeries(seriesIdx).points.add(new ChartModel.DataPoint(x, y, label));
    }

    @Override
    public void onReferenceLine(int axis, float value, int colorSlot, int flags, String label) {
        if (failed) return;
        if ((axis != ChartModel.AXIS_X && axis != ChartModel.AXIS_Y && axis != ChartModel.AXIS_Y2)
                || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT
                || (flags & ~ChartModel.ALL_REF_LINE_FLAGS) != 0) { failed = true; return; }
        referenceLines.add(new ChartModel.ReferenceLine(axis, value, ChartModel.ColorSlot.fromWire(colorSlot), (flags & ChartModel.REF_LINE_FLAG_DASHED) != 0, label));
    }

    @Override
    public void onTreemapGroup(int groupIdx, int colorSlot, int flags, String label) {
        if (failed) return;
        if (groupIdx < 0 || groupIdx >= ChartModel.MAX_TREEMAP_GROUPS
                || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT
                || flags != 0) {
            failed = true;
            return;
        }
        final MutableGroup g = ensureGroup(groupIdx);
        g.label = label;
        g.colorSlot = ChartModel.ColorSlot.fromWire(colorSlot);
    }

    @Override
    public void onTreemapTile(int groupIdx, float weight, int colorSlot, int flags, String label, String detail) {
        if (failed) return;
        if (groupIdx < 0 || groupIdx >= ChartModel.MAX_TREEMAP_GROUPS
                || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT
                || (flags & ~ChartModel.ALL_TILE_FLAGS) != 0) {
            failed = true;
            return;
        }
        ensureGroup(groupIdx).items.add(new ChartModel.TreemapItem(
                label, detail, weight, ChartModel.ColorSlot.fromWire(colorSlot), (flags & ChartModel.TILE_FLAG_HATCHED) != 0));
    }

    @Override
    public void onHeatmapCell(int row, int col, float value, int colorSlot, int flags, String label) {
        if (failed) return;
        if (row < 0 || row >= ChartModel.MAX_HEATMAP_DIM || col < 0 || col >= ChartModel.MAX_HEATMAP_DIM
                || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT || flags != 0) { failed = true; return; }
        heatmapCells.add(new ChartModel.HeatmapCell(row, col, value, ChartModel.ColorSlot.fromWire(colorSlot), label));
    }
    @Override
    public void onSecondaryAxis(int y2Scale, int y2Format, float y2Min, float y2Max) {
        final ChartModel.AxisScale s = enumFromWire(ChartModel.AxisScale.values(), y2Scale);
        final ChartModel.AxisFormat f = enumFromWire(ChartModel.AxisFormat.values(), y2Format);
        if (s == null || f == null) { failed = true; return; }
        this.y2Scale = s;
        this.y2Format = f;
        this.y2Min = y2Min;
        this.y2Max = y2Max;
    }
    @Override
    public void onPieConfig(float innerRadiusRatio, float paddingAngle) {
        if (innerRadiusRatio < 0f || innerRadiusRatio > 0.95f || paddingAngle < 0f || paddingAngle > 45.0f) { failed = true; return; }
        this.hasPieConfig = true;
        this.innerRadiusRatio = innerRadiusRatio;
        this.paddingAngle = paddingAngle;
    }
    @Override
    public void onPointColor(int seriesIdx, int pointIdx, int colorSlot) {
        if (seriesIdx < 0 || seriesIdx >= ChartModel.MAX_CHART_SERIES || colorSlot < 0 || colorSlot >= ChartModel.COLOR_SLOT_COUNT) {
            failed = true; return;
        }
        if (seriesIdx < series.size()) {
            final List<ChartModel.DataPoint> pts = series.get(seriesIdx).points;
            if (pointIdx >= 0 && pointIdx < pts.size()) {
                final ChartModel.DataPoint p = pts.get(pointIdx);
                pts.set(pointIdx, new ChartModel.DataPoint(p.x, p.y, p.label, ChartModel.ColorSlot.fromWire(colorSlot)));
            }
        }
    }

    private static void setIndexed(List<String> list, int idx, String val) {
        if (idx < 0 || idx >= ChartModel.MAX_AXIS_LABELS) return;
        while (list.size() <= idx) list.add("");
        list.set(idx, val);
    }

    private MutableSeries ensureSeries(int idx) {
        while (series.size() <= idx) series.add(new MutableSeries(ChartModel.ColorSlot.series(series.size())));
        return series.get(idx);
    }

    private MutableGroup ensureGroup(int idx) {
        while (groups.size() <= idx) groups.add(new MutableGroup(ChartModel.ColorSlot.series(groups.size())));
        return groups.get(idx);
    }

    ChartModel.Spec build() {
        final List<ChartModel.Series> outSeries = new ArrayList<>(series.size());
        for (MutableSeries ms : series) {
            outSeries.add(new ChartModel.Series(
                    ms.name, ms.colorSlot, ms.areaFill, ms.dashed, ms.smooth, ms.secondaryAxis, ms.seriesKind, ms.points));
        }
        final List<ChartModel.TreemapGroup> outGroups = new ArrayList<>(groups.size());
        for (MutableGroup mg : groups) {
            outGroups.add(new ChartModel.TreemapGroup(mg.label, mg.colorSlot, mg.items));
        }
        return new ChartModel.Spec(
                contentHash, kind, horizontal, showGrid, showAxes, showLegend, hasYMin, hasYMax,
                yScale, yFormat, weighting, yMin, yMax,
                hasY2Min, hasY2Max, y2Scale, y2Format, y2Min, y2Max,
                hasPieConfig, innerRadiusRatio, paddingAngle,
                xTitle, yTitle, y2Title, centerMetric, centerLabel,
                new ArrayList<>(xLabels), new ArrayList<>(yLabels), outSeries,
                new ArrayList<>(referenceLines), outGroups, new ArrayList<>(heatmapCells));
    }
}
