package io.github.nativeview.modules.charts;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.charts.generated.NvChartSpec;
import io.github.nativeview.modules.charts.generated.NvChartsTables;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Pure-JVM immutable decoded model for an {@code nv.chart} row, its {@code nv.res.chart_palette},
 * and its validated {@code nv.res.chart_spec} flat binary operation stream.
 *
 * <p>Decodes {@code ChartSpec} exclusively through the generated {@link NvChartSpec} decoder and
 * enforces exact parity with {@code nativeview_charts::ChartSpec::validate} (XXH64 {@code content_hash},
 * header enum discriminants, and flag masks).
 */
public final class ChartModel {
    public static final int AXIS_X = 0;
    public static final int AXIS_Y = 1;
    public static final int AXIS_X_TITLE = 2;
    public static final int AXIS_Y_TITLE = 3;

    public static final int FLAG_HORIZONTAL = 1 << 0;
    public static final int FLAG_SHOW_GRID = 1 << 1;
    public static final int FLAG_SHOW_AXES = 1 << 2;
    public static final int FLAG_SHOW_LEGEND = 1 << 3;
    public static final int FLAG_HAS_Y_MIN = 1 << 4;
    public static final int FLAG_HAS_Y_MAX = 1 << 5;
    public static final int ALL_CHART_FLAGS =
            FLAG_HORIZONTAL | FLAG_SHOW_GRID | FLAG_SHOW_AXES | FLAG_SHOW_LEGEND | FLAG_HAS_Y_MIN | FLAG_HAS_Y_MAX;

    public static final int MAX_CHART_SERIES = 256;
    public static final int MAX_TREEMAP_GROUPS = 256;
    public static final int MAX_AXIS_LABELS = 4096;
    public static final int MAX_HEATMAP_DIM = 1024;
    public static final int COLOR_SLOT_COUNT = 14;

    public static final int SERIES_FLAG_AREA_FILL = 1 << 0;
    public static final int SERIES_FLAG_DASHED = 1 << 1;
    public static final int ALL_SERIES_FLAGS = SERIES_FLAG_AREA_FILL | SERIES_FLAG_DASHED;
    public static final int REF_LINE_FLAG_DASHED = 1 << 0;
    public static final int ALL_REF_LINE_FLAGS = REF_LINE_FLAG_DASHED;
    public static final int TILE_FLAG_HATCHED = 1 << 0;
    public static final int ALL_TILE_FLAGS = TILE_FLAG_HATCHED;

    @FunctionalInterface
    public interface ResourceLookup {
        byte[] fetch(int resourceId);
    }

    @FunctionalInterface
    public interface BufferResourceLookup {
        ByteBuffer fetch(int resourceId);
    }

    private static <E extends Enum<E>> E enumFromWire(E[] all, int raw) {
        return (raw >= 0 && raw < all.length) ? all[raw] : null;
    }

    public enum Kind {
        BAR(0), STACKED_BAR(1), LINE(2), AREA(3), SPARKLINE(4), TREEMAP(5), HEATMAP(6);
        public final int wireValue;
        Kind(int wireValue) { this.wireValue = wireValue; }
    }

    public enum AxisScale {
        LINEAR(0), LOG10(1);
        public final int wireValue;
        AxisScale(int wireValue) { this.wireValue = wireValue; }
    }

    public enum AxisFormat {
        AUTO(0), NUMBER(1), PERCENT(2), DURATION_NS(3), BYTES(4);
        public final int wireValue;
        AxisFormat(int wireValue) { this.wireValue = wireValue; }
    }

    public enum TreemapWeighting {
        RAW(0), SQRT(1), EQUAL(2);
        public final int wireValue;
        TreemapWeighting(int wireValue) { this.wireValue = wireValue; }
    }

    public enum ColorSlot {
        SERIES0(0), SERIES1(1), SERIES2(2), SERIES3(3), SERIES4(4), SERIES5(5),
        BG(6), SURFACE(7), GRID(8), AXIS(9), TEXT(10), TEXT_MUTED(11), FOCUS(12), THRESHOLD(13);
        public final int wireValue;
        ColorSlot(int wireValue) { this.wireValue = wireValue; }
        public static ColorSlot fromWire(int raw) {
            final ColorSlot[] all = values();
            return (raw >= 0 && raw < all.length) ? all[raw] : SERIES0;
        }
        public static ColorSlot series(int idx) {
            return values()[Math.floorMod(idx, 6)];
        }
    }

    /** Resolved 14-slot RGBA chart palette ({@code nv.res.chart_palette}, 56 bytes). */
    public static final class Palette {
        public static final int WORD_COUNT = 14;
        public static final int BYTE_COUNT = WORD_COUNT * 4;

        public final int bg, surface, grid, axis, text, textMuted, focus, threshold;
        private final int[] series;

        private static final int[] DEFAULT_DARK_SERIES = new int[] {
            rgba(0x38, 0xBD, 0xF8, 0xFF), rgba(0x34, 0xD3, 0x99, 0xFF),
            rgba(0xFB, 0xBF, 0x24, 0xFF), rgba(0xA7, 0x8B, 0xFA, 0xFF),
            rgba(0xFB, 0x71, 0x85, 0xFF), rgba(0x94, 0xA3, 0xB8, 0xFF),
        };

        public static final Palette DEFAULT_DARK = new Palette(
                rgba(0x09, 0x09, 0x0B, 0xFF), rgba(0x18, 0x18, 0x1B, 0xFF),
                rgba(0xFA, 0xFA, 0xFA, 0x24), rgba(0x52, 0x52, 0x5B, 0xFF),
                rgba(0xF4, 0xF4, 0xF5, 0xFF), rgba(0xA1, 0xA1, 0xAA, 0xFF),
                rgba(0x38, 0xBD, 0xF8, 0xFF), rgba(0xF5, 0x9E, 0x0B, 0xFF),
                DEFAULT_DARK_SERIES);

        public static final Palette DEFAULT_LIGHT = new Palette(
                rgba(0xFF, 0xFF, 0xFF, 0xFF), rgba(0xF4, 0xF4, 0xF5, 0xFF),
                rgba(0x18, 0x18, 0x1B, 0x1E), rgba(0x71, 0x71, 0x7A, 0xFF),
                rgba(0x18, 0x18, 0x1B, 0xFF), rgba(0x52, 0x52, 0x5B, 0xFF),
                rgba(0x02, 0x84, 0xC7, 0xFF), rgba(0xB4, 0x53, 0x09, 0xFF),
                new int[] {
                    rgba(0x02, 0x84, 0xC7, 0xFF), rgba(0x05, 0x96, 0x69, 0xFF),
                    rgba(0xB4, 0x53, 0x09, 0xFF), rgba(0x7C, 0x3A, 0xED, 0xFF),
                    rgba(0xE1, 0x1D, 0x48, 0xFF), rgba(0x47, 0x55, 0x69, 0xFF),
                });

        public Palette(int bg, int surface, int grid, int axis, int text, int textMuted, int focus, int threshold, int[] series) {
            this.bg = bg;
            this.surface = surface;
            this.grid = grid;
            this.axis = axis;
            this.text = text;
            this.textMuted = textMuted;
            this.focus = focus;
            this.threshold = threshold;
            this.series = new int[6];
            for (int i = 0; i < 6; i++) {
                this.series[i] = (series != null && i < series.length) ? series[i] : DEFAULT_DARK_SERIES[i];
            }
        }

        private static int rgba(int r, int g, int b, int a) {
            return (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);
        }

        public int colorRgba(ColorSlot slot) {
            switch (slot) {
                case SERIES0: return series[0];
                case SERIES1: return series[1];
                case SERIES2: return series[2];
                case SERIES3: return series[3];
                case SERIES4: return series[4];
                case SERIES5: return series[5];
                case BG: return bg;
                case SURFACE: return surface;
                case GRID: return grid;
                case AXIS: return axis;
                case TEXT: return text;
                case TEXT_MUTED: return textMuted;
                case FOCUS: return focus;
                case THRESHOLD: return threshold;
                default: return series[0];
            }
        }

        public int colorArgb(ColorSlot slot) {
            return Rgba.toArgb(colorRgba(slot));
        }

        public static Palette decode(ByteBuffer buf, int offset, int length) {
            if (buf == null || offset < 0 || length != BYTE_COUNT || length > ((Buffer) buf).limit() - offset) {
                return null;
            }
            final ByteBuffer le = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
            final int[] s = new int[6];
            for (int i = 0; i < 6; i++) {
                s[i] = le.getInt(offset + (8 + i) * 4);
            }
            return new Palette(
                    le.getInt(offset),
                    le.getInt(offset + 4),
                    le.getInt(offset + 8),
                    le.getInt(offset + 12),
                    le.getInt(offset + 16),
                    le.getInt(offset + 20),
                    le.getInt(offset + 24),
                    le.getInt(offset + 28),
                    s);
        }

        public static Palette decode(byte[] bytes) {
            return bytes == null ? null : decode(ByteBuffer.wrap(bytes), 0, bytes.length);
        }
    }

    public static final class DataPoint {
        public final float x, y;
        public final String label;
        public DataPoint(float x, float y, String label) {
            this.x = x;
            this.y = y;
            this.label = label == null ? "" : label;
        }
    }

    public static final class Series {
        public final String name;
        public final ColorSlot colorSlot;
        public final boolean areaFill;
        public final boolean dashed;
        public final List<DataPoint> points;
        public Series(String name, ColorSlot colorSlot, boolean areaFill, boolean dashed, List<DataPoint> points) {
            this.name = name == null ? "" : name;
            this.colorSlot = Objects.requireNonNull(colorSlot, "colorSlot");
            this.areaFill = areaFill;
            this.dashed = dashed;
            this.points = Collections.unmodifiableList(new ArrayList<>(points));
        }
    }

    public static final class ReferenceLine {
        public final int axis;
        public final float value;
        public final ColorSlot colorSlot;
        public final boolean dashed;
        public final String label;
        public ReferenceLine(int axis, float value, ColorSlot colorSlot, boolean dashed, String label) {
            this.axis = axis;
            this.value = value;
            this.colorSlot = Objects.requireNonNull(colorSlot, "colorSlot");
            this.dashed = dashed;
            this.label = label == null ? "" : label;
        }
    }

    public static final class TreemapItem {
        public final String label, detail;
        public final float weight;
        public final ColorSlot colorSlot;
        public final boolean hatched;
        public TreemapItem(String label, String detail, float weight, ColorSlot colorSlot, boolean hatched) {
            this.label = label == null ? "" : label;
            this.detail = detail == null ? "" : detail;
            this.weight = weight;
            this.colorSlot = Objects.requireNonNull(colorSlot, "colorSlot");
            this.hatched = hatched;
        }
    }

    public static final class TreemapGroup {
        public final String label;
        public final ColorSlot colorSlot;
        public final List<TreemapItem> items;
        public TreemapGroup(String label, ColorSlot colorSlot, List<TreemapItem> items) {
            this.label = label == null ? "" : label;
            this.colorSlot = Objects.requireNonNull(colorSlot, "colorSlot");
            this.items = Collections.unmodifiableList(new ArrayList<>(items));
        }
    }

    public static final class HeatmapCell {
        public final int row, col;
        public final float value;
        public final ColorSlot colorSlot;
        public final String label;
        public HeatmapCell(int row, int col, float value, ColorSlot colorSlot, String label) {
            this.row = row;
            this.col = col;
            this.value = value;
            this.colorSlot = Objects.requireNonNull(colorSlot, "colorSlot");
            this.label = label == null ? "" : label;
        }
    }

    /**
     * Identifies one selectable chart element: {@code (groupIdx, itemIdx)} for treemaps or
     * {@code (row, col)} for heatmaps.
     */
    public static final class Selection {
        public final int groupIdx;
        public final int itemIdx;

        public Selection(int groupIdx, int itemIdx) {
            this.groupIdx = groupIdx;
            this.itemIdx = itemIdx;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Selection)) return false;
            final Selection other = (Selection) o;
            return groupIdx == other.groupIdx && itemIdx == other.itemIdx;
        }

        @Override
        public int hashCode() {
            return 31 * groupIdx + itemIdx;
        }

        @Override
        public String toString() {
            return "Selection(" + groupIdx + ", " + itemIdx + ")";
        }
    }

    /** Decoded {@code nv.res.chart_spec} flat op stream. */
    public static final class Spec {
        public final long contentHash;
        public final Kind kind;
        public final boolean horizontal, showGrid, showAxes, showLegend, hasYMin, hasYMax;
        public final AxisScale yScale;
        public final AxisFormat yFormat;
        public final TreemapWeighting weighting;
        public final float yMin, yMax;
        public final String xTitle, yTitle;
        public final List<String> xLabels, yLabels;
        public final List<Series> series;
        public final List<ReferenceLine> referenceLines;
        public final List<TreemapGroup> treemapGroups;
        public final List<HeatmapCell> heatmapCells;

        Spec(
                long contentHash, Kind kind,
                boolean horizontal, boolean showGrid, boolean showAxes, boolean showLegend,
                boolean hasYMin, boolean hasYMax, AxisScale yScale, AxisFormat yFormat,
                TreemapWeighting weighting, float yMin, float yMax,
                String xTitle, String yTitle, List<String> xLabels, List<String> yLabels,
                List<Series> series, List<ReferenceLine> referenceLines,
                List<TreemapGroup> treemapGroups, List<HeatmapCell> heatmapCells) {
            this.contentHash = contentHash;
            this.kind = kind;
            this.horizontal = horizontal;
            this.showGrid = showGrid;
            this.showAxes = showAxes;
            this.showLegend = showLegend;
            this.hasYMin = hasYMin;
            this.hasYMax = hasYMax;
            this.yScale = yScale;
            this.yFormat = yFormat;
            this.weighting = weighting;
            this.yMin = yMin;
            this.yMax = yMax;
            this.xTitle = xTitle;
            this.yTitle = yTitle;
            this.xLabels = Collections.unmodifiableList(xLabels);
            this.yLabels = Collections.unmodifiableList(yLabels);
            this.series = Collections.unmodifiableList(series);
            this.referenceLines = Collections.unmodifiableList(referenceLines);
            this.treemapGroups = Collections.unmodifiableList(treemapGroups);
            this.heatmapCells = Collections.unmodifiableList(heatmapCells);
        }

        public static Spec decode(byte[] bytes) {
            return bytes == null ? null : decode(ByteBuffer.wrap(bytes), 0, bytes.length);
        }

        public static Spec decode(ByteBuffer buf, int offset, int length) {
            if (buf == null || offset < 0 || length < NvChartSpec.HEADER_SIZE
                    || (length & 3) != 0 || length > ((Buffer) buf).limit() - offset) {
                return null;
            }
            // Verify XXH64 content_hash BEFORE streaming/allocating ops so forged or corrupted
            // buffers fail fast with zero model allocations.
            final int hashLo = readI32Le(buf, offset + 4);
            final int hashHi = readI32Le(buf, offset + 8);
            final long expectedHash = (hashLo & 0xFFFF_FFFFL) | ((long) hashHi << 32);
            if (hashWords(buf, offset + 12, length - 12) != expectedHash) {
                return null;
            }
            if (NvChartSpec.validate(buf, offset, length) != null) return null;

            final SpecCollector collector = new SpecCollector();
            NvChartSpec.streamValidated(buf, offset, collector);
            if (collector.failed) return null;
            return collector.build();
        }
    }

    public final Spec spec;
    public final Palette palette;
    public final String title;
    public final String ariaLabel;
    /** Active chart element selection, or {@code null} when nothing is selected. */
    public final Selection selected;

    public ChartModel(Spec spec, Palette palette, String title, String ariaLabel) {
        this(spec, palette, title, ariaLabel, null);
    }

    public ChartModel(Spec spec, Palette palette, String title, String ariaLabel, Selection selected) {
        this.spec = Objects.requireNonNull(spec, "spec");
        this.palette = palette == null ? Palette.DEFAULT_DARK : palette;
        this.title = title == null ? "" : title;
        this.ariaLabel = ariaLabel == null ? "" : ariaLabel;
        this.selected = selected;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof ChartModel)) return false;
        final ChartModel other = (ChartModel) o;
        return Objects.equals(spec, other.spec)
                && Objects.equals(palette, other.palette)
                && Objects.equals(title, other.title)
                && Objects.equals(ariaLabel, other.ariaLabel)
                && Objects.equals(selected, other.selected);
    }

    @Override
    public int hashCode() {
        return Objects.hash(spec, palette, title, ariaLabel, selected);
    }

    /**
     * Decodes the optional {@code (selected_group, selected_item)} selection pair from an
     * {@code nv.chart} row, returning {@code null} when either field is absent.
     */
    public static Selection decodeSelection(TableReader table, int row) {
        if (table == null
                || !NvChartsTables.Chart.SELECTED_GROUP.fits(table.words())
                || !NvChartsTables.Chart.SELECTED_ITEM.fits(table.words())) {
            return null;
        }
        if (!table.isPresent(row, NvChartsTables.Chart.SELECTED_GROUP)
                || !table.isPresent(row, NvChartsTables.Chart.SELECTED_ITEM)) {
            return null;
        }
        final int groupIdx = table.u32(row, NvChartsTables.Chart.SELECTED_GROUP);
        final int itemIdx = table.u32(row, NvChartsTables.Chart.SELECTED_ITEM);
        if (groupIdx < 0 || groupIdx > 0xFFFF || itemIdx < 0 || itemIdx > 0xFFFF) {
            return null;
        }
        return new Selection(groupIdx, itemIdx);
    }

    public static ChartModel decode(SceneReader reader, int node, ResourceLookup resources) {
        if (reader == null || resources == null) return null;
        return decodeBuffer(reader, reader.findTable(NvChartsTables.Chart.KEY), node, id -> {
            final byte[] raw = resources.fetch(id);
            return raw == null ? null : ByteBuffer.wrap(raw);
        });
    }

    public static ChartModel decodeBuffer(SceneReader reader, TableReader table, int node, BufferResourceLookup resources) {
        if (reader == null || table == null || resources == null) return null;
        if (!NvChartsTables.Chart.KEY.equals(table.key()) || table.words() < NvChartsTables.Chart.WORDS) return null;
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final int specId = table.u32(row, NvChartsTables.Chart.SPEC);
        if (specId == 0) return null;
        final ByteBuffer specBuf = resources.fetch(specId);
        if (specBuf == null) return null;
        final Spec spec = Spec.decode(specBuf, specBuf.position(), specBuf.remaining());
        if (spec == null) return null;

        Palette palette = Palette.DEFAULT_DARK;
        final int paletteId = table.u32(row, NvChartsTables.Chart.PALETTE);
        if (paletteId != 0) {
            final ByteBuffer palBuf = resources.fetch(paletteId);
            if (palBuf != null) {
                final Palette decodedPal = Palette.decode(palBuf, palBuf.position(), palBuf.remaining());
                if (decodedPal != null) palette = decodedPal;
            }
        }

        final String title = reader.text(table, row, NvChartsTables.Chart.TITLE);
        final String ariaLabel = reader.text(table, row, NvChartsTables.Chart.ARIA_LABEL);
        final Selection selected = decodeSelection(table, row);
        return new ChartModel(spec, palette, title, ariaLabel, selected);
    }

    private static int readI32Le(ByteBuffer buf, int pos) {
        final int v = buf.getInt(pos);
        return buf.order() == ByteOrder.LITTLE_ENDIAN ? v : Integer.reverseBytes(v);
    }

    private static long hashWords(ByteBuffer buf, int offset, int length) {
        if (buf.hasArray()) {
            return Xxh64.hash(buf.array(), buf.arrayOffset() + offset, length, 0L);
        }
        final boolean isLe = buf.order() == ByteOrder.LITTLE_ENDIAN;
        final Xxh64.Hasher hasher = new Xxh64.Hasher(0L);
        final int end = offset + length;
        for (int p = offset; p + 4 <= end; p += 4) {
            final int raw = buf.getInt(p);
            hasher.updateU32(isLe ? raw : Integer.reverseBytes(raw));
        }
        return hasher.digest();
    }

    private static final class MutableSeries {
        String name = "";
        ColorSlot colorSlot;
        boolean areaFill;
        boolean dashed;
        final List<DataPoint> points = new ArrayList<>();
        MutableSeries(ColorSlot colorSlot) { this.colorSlot = colorSlot; }
    }

    private static final class MutableGroup {
        String label = "";
        ColorSlot colorSlot;
        final List<TreemapItem> items = new ArrayList<>();
        MutableGroup(ColorSlot colorSlot) { this.colorSlot = colorSlot; }
    }

    private static final class SpecCollector implements NvChartSpec.Sink {
        boolean failed;
        long contentHash;
        Kind kind = Kind.BAR;
        boolean horizontal, showGrid, showAxes, showLegend, hasYMin, hasYMax;
        AxisScale yScale = AxisScale.LINEAR;
        AxisFormat yFormat = AxisFormat.AUTO;
        TreemapWeighting weighting = TreemapWeighting.SQRT;
        float yMin, yMax;
        String xTitle = "", yTitle = "";
        final List<String> xLabels = new ArrayList<>();
        final List<String> yLabels = new ArrayList<>();
        final List<MutableSeries> series = new ArrayList<>();
        final List<ReferenceLine> referenceLines = new ArrayList<>();
        final List<MutableGroup> groups = new ArrayList<>();
        final List<HeatmapCell> heatmapCells = new ArrayList<>();

        @Override
        public void onHeader(int hashLo, int hashHi, int rawKind, int flags, int rawScale, int rawFmt, int rawW, float yMin, float yMax) {
            final Kind k = enumFromWire(Kind.values(), rawKind);
            final AxisScale s = enumFromWire(AxisScale.values(), rawScale);
            final AxisFormat f = enumFromWire(AxisFormat.values(), rawFmt);
            final TreemapWeighting w = enumFromWire(TreemapWeighting.values(), rawW);
            if (k == null || s == null || f == null || w == null || (flags & ~ALL_CHART_FLAGS) != 0) {
                failed = true;
                return;
            }
            this.contentHash = (hashLo & 0xFFFF_FFFFL) | ((long) hashHi << 32);
            this.kind = k;
            this.horizontal = (flags & FLAG_HORIZONTAL) != 0;
            this.showGrid = (flags & FLAG_SHOW_GRID) != 0;
            this.showAxes = (flags & FLAG_SHOW_AXES) != 0;
            this.showLegend = (flags & FLAG_SHOW_LEGEND) != 0;
            this.hasYMin = (flags & FLAG_HAS_Y_MIN) != 0;
            this.hasYMax = (flags & FLAG_HAS_Y_MAX) != 0;
            this.yScale = s;
            this.yFormat = f;
            this.weighting = w;
            this.yMin = yMin;
            this.yMax = yMax;
        }

        @Override
        public void onAxisLabel(int axis, int idx, String label) {
            if (failed) return;
            if (axis < 0 || axis > AXIS_Y_TITLE || idx < 0 || idx >= MAX_AXIS_LABELS) {
                failed = true;
                return;
            }
            switch (axis) {
                case AXIS_X: setIndexed(xLabels, idx, label); break;
                case AXIS_Y: setIndexed(yLabels, idx, label); break;
                case AXIS_X_TITLE: xTitle = label; break;
                case AXIS_Y_TITLE: yTitle = label; break;
                default: failed = true; break;
            }
        }

        @Override
        public void onSeriesMeta(int seriesIdx, int colorSlot, int flags, String name) {
            if (failed) return;
            if (seriesIdx < 0 || seriesIdx >= MAX_CHART_SERIES
                    || colorSlot < 0 || colorSlot >= COLOR_SLOT_COUNT
                    || (flags & ~ALL_SERIES_FLAGS) != 0) {
                failed = true;
                return;
            }
            final MutableSeries s = ensureSeries(seriesIdx);
            s.name = name;
            s.colorSlot = ColorSlot.fromWire(colorSlot);
            s.areaFill = (flags & SERIES_FLAG_AREA_FILL) != 0;
            s.dashed = (flags & SERIES_FLAG_DASHED) != 0;
        }

        @Override
        public void onDataPoint(int seriesIdx, float x, float y, String label) {
            if (failed) return;
            if (seriesIdx < 0 || seriesIdx >= MAX_CHART_SERIES) {
                failed = true;
                return;
            }
            ensureSeries(seriesIdx).points.add(new DataPoint(x, y, label));
        }

        @Override
        public void onReferenceLine(int axis, float value, int colorSlot, int flags, String label) {
            if (failed) return;
            if (axis < 0 || axis > AXIS_Y
                    || colorSlot < 0 || colorSlot >= COLOR_SLOT_COUNT
                    || (flags & ~ALL_REF_LINE_FLAGS) != 0) {
                failed = true;
                return;
            }
            referenceLines.add(new ReferenceLine(axis, value, ColorSlot.fromWire(colorSlot), (flags & REF_LINE_FLAG_DASHED) != 0, label));
        }

        @Override
        public void onTreemapGroup(int groupIdx, int colorSlot, int flags, String label) {
            if (failed) return;
            if (groupIdx < 0 || groupIdx >= MAX_TREEMAP_GROUPS
                    || colorSlot < 0 || colorSlot >= COLOR_SLOT_COUNT
                    || flags != 0) {
                failed = true;
                return;
            }
            final MutableGroup g = ensureGroup(groupIdx);
            g.label = label;
            g.colorSlot = ColorSlot.fromWire(colorSlot);
        }

        @Override
        public void onTreemapTile(int groupIdx, float weight, int colorSlot, int flags, String label, String detail) {
            if (failed) return;
            if (groupIdx < 0 || groupIdx >= MAX_TREEMAP_GROUPS
                    || colorSlot < 0 || colorSlot >= COLOR_SLOT_COUNT
                    || (flags & ~ALL_TILE_FLAGS) != 0) {
                failed = true;
                return;
            }
            ensureGroup(groupIdx).items.add(new TreemapItem(
                    label, detail, weight, ColorSlot.fromWire(colorSlot), (flags & TILE_FLAG_HATCHED) != 0));
        }

        @Override
        public void onHeatmapCell(int row, int col, float value, int colorSlot, int flags, String label) {
            if (failed) return;
            if (row < 0 || row >= MAX_HEATMAP_DIM
                    || col < 0 || col >= MAX_HEATMAP_DIM
                    || colorSlot < 0 || colorSlot >= COLOR_SLOT_COUNT
                    || flags != 0) {
                failed = true;
                return;
            }
            heatmapCells.add(new HeatmapCell(row, col, value, ColorSlot.fromWire(colorSlot), label));
        }

        private static void setIndexed(List<String> list, int idx, String val) {
            if (idx < 0 || idx >= MAX_AXIS_LABELS) return;
            while (list.size() <= idx) list.add("");
            list.set(idx, val);
        }

        private MutableSeries ensureSeries(int idx) {
            while (series.size() <= idx) series.add(new MutableSeries(ColorSlot.series(series.size())));
            return series.get(idx);
        }

        private MutableGroup ensureGroup(int idx) {
            while (groups.size() <= idx) groups.add(new MutableGroup(ColorSlot.series(groups.size())));
            return groups.get(idx);
        }

        Spec build() {
            final List<Series> outSeries = new ArrayList<>(series.size());
            for (MutableSeries ms : series) {
                outSeries.add(new Series(ms.name, ms.colorSlot, ms.areaFill, ms.dashed, ms.points));
            }
            final List<TreemapGroup> outGroups = new ArrayList<>(groups.size());
            for (MutableGroup mg : groups) {
                outGroups.add(new TreemapGroup(mg.label, mg.colorSlot, mg.items));
            }
            return new Spec(
                    contentHash, kind, horizontal, showGrid, showAxes, showLegend, hasYMin, hasYMax,
                    yScale, yFormat, weighting, yMin, yMax, xTitle, yTitle,
                    new ArrayList<>(xLabels), new ArrayList<>(yLabels), outSeries,
                    new ArrayList<>(referenceLines), outGroups, new ArrayList<>(heatmapCells));
        }
    }
}
