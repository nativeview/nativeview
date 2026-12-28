package io.github.nativeview.charts.example

import io.github.nativeview.modules.charts.ChartModel

/** Packs 8-bit channels into NativeView little-endian wire RGBA (`r | g << 8 | b << 16 | a << 24`). */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

/** All 7 [ChartModel.Kind] visualizations exposed in the Android Views showcase. */
enum class ShowcaseKind(
    val chartKind: ChartModel.Kind,
    val label: String,
    val tag: String,
    val title: String,
    val subtitle: String,
    val isCartesian: Boolean,
) {
    Line(
        chartKind = ChartModel.Kind.LINE,
        label = "Line",
        tag = "kind_line",
        title = "Request Throughput (Linear / Log10)",
        subtitle = "Two-series polyline (solid + dashed) spanning two orders of magnitude with SLA threshold.",
        isCartesian = true,
    ),
    Area(
        chartKind = ChartModel.Kind.AREA,
        label = "Area",
        tag = "kind_area",
        title = "Cumulative Traffic Volume",
        subtitle = "Filled multi-series area curves with translucent fills and target reference line.",
        isCartesian = true,
    ),
    Bar(
        chartKind = ChartModel.Kind.BAR,
        label = "Bar",
        tag = "kind_bar",
        title = "Regional Throughput Comparison",
        subtitle = "Grouped two-series vertical bars with gridlines, legend, and capacity reference line.",
        isCartesian = true,
    ),
    StackedBar(
        chartKind = ChartModel.Kind.STACKED_BAR,
        label = "StackedBar",
        tag = "kind_stacked_bar",
        title = "Service Latency Breakdown",
        subtitle = "Three-series stacked bars (Layout, Paint, Commit) against a budget threshold.",
        isCartesian = true,
    ),
    Sparkline(
        chartKind = ChartModel.Kind.SPARKLINE,
        label = "Sparkline",
        tag = "kind_sparkline",
        title = "Frame Pacing Trend",
        subtitle = "Compact inline trendline without axes or grid chrome (Y-axis scale toggle disabled).",
        isCartesian = false,
    ),
    Treemap(
        chartKind = ChartModel.Kind.TREEMAP,
        label = "Treemap",
        tag = "kind_treemap",
        title = "Workspace Module Footprint",
        subtitle = "Nested squarified treemap with grouped tiles, size captions, and hatched cell.",
        isCartesian = false,
    ),
    Heatmap(
        chartKind = ChartModel.Kind.HEATMAP,
        label = "Heatmap",
        tag = "kind_heatmap",
        title = "Host Latency Matrix",
        subtitle = "2D matrix across render hosts and chart kinds with per-cell latency annotations.",
        isCartesian = false,
    ),
    Pie(
        chartKind = ChartModel.Kind.PIE,
        label = "Pie",
        tag = "kind_pie",
        title = "Traffic Distribution",
        subtitle = "Polar pie chart with proportional slices and palette slots.",
        isCartesian = false,
    ),
    Donut(
        chartKind = ChartModel.Kind.DONUT,
        label = "Donut",
        tag = "kind_donut",
        title = "Plan Revenue Split",
        subtitle = "Polar donut chart with inner cutout and center metric.",
        isCartesian = false,
    ),
    Composed(
        chartKind = ChartModel.Kind.COMPOSED,
        label = "Composed",
        tag = "kind_composed",
        title = "Orders & Conversion Rate",
        subtitle = "Mixed bar and line series sharing categories with dual Y-axes.",
        isCartesian = true,
    ),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseKind = entries.getOrElse(ordinal) { Line }
    }
}

/** Y-axis scale modes selectable for Cartesian chart kinds. */
enum class ShowcaseScale(
    val axisScale: ChartModel.AxisScale,
    val label: String,
) {
    Linear(ChartModel.AxisScale.LINEAR, "Linear"),
    Log10(ChartModel.AxisScale.LOG10, "Log10"),
    ;

    fun toggled(): ShowcaseScale = when (this) {
        Linear -> Log10
        Log10 -> Linear
    }

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseScale = entries.getOrElse(ordinal) { Linear }
    }
}

/** Palette presets selectable in the showcase toolbar (`nv.res.chart_palette`). */
enum class ShowcasePalette(
    val label: String,
    val tag: String,
) {
    Dark("Dark", "palette_dark"),
    Light("Light", "palette_light"),
    Ocean("Ocean", "palette_ocean"),
    ;

    fun toChartPalette(): ChartModel.Palette = when (this) {
        Dark -> ChartModel.Palette.DEFAULT_DARK
        Light -> ChartModel.Palette.DEFAULT_LIGHT
        Ocean -> OCEAN_PALETTE
    }

    companion object {
        /** Deep-navy high-contrast custom palette matching the cross-platform charts showcase. */
        val OCEAN_PALETTE: ChartModel.Palette = ChartModel.Palette(
            packRgba(0x08, 0x18, 0x2A), // bg
            packRgba(0x0F, 0x29, 0x42), // surface
            packRgba(0x7D, 0xD3, 0xFC, 0x33), // grid
            packRgba(0x38, 0xBD, 0xF8), // axis
            packRgba(0xE0, 0xF2, 0xFE), // text
            packRgba(0x7D, 0xD3, 0xFC), // textMuted
            packRgba(0xFB, 0xBF, 0x24), // focus
            packRgba(0xF4, 0x3F, 0x5E), // threshold
            intArrayOf(
                packRgba(0x22, 0xD3, 0xEE),
                packRgba(0xFB, 0x92, 0x3C),
                packRgba(0xA3, 0xE6, 0x35),
                packRgba(0xE8, 0x79, 0xF9),
                packRgba(0xF4, 0x3F, 0x5E),
                packRgba(0x94, 0xA3, 0xB8),
            ),
        )

        fun fromOrdinal(ordinal: Int): ShowcasePalette = entries.getOrElse(ordinal) { Dark }
    }
}

/** Metrics extracted from an encoded `nv.res.chart_spec` payload for status display. */
data class SpecMetrics(
    val datumCount: Int,
    val opCount: Int,
    val byteCount: Int,
)

/** Key controlling `nv.res.chart_spec` generation (independent of palette switches). */
data class SpecKey(
    val kind: ShowcaseKind,
    val yScale: ShowcaseScale,
    val revision: Int,
)

/** Immutable showcase state driving `nv.chart` frames. */
data class ShowcaseConfig(
    val kind: ShowcaseKind = ShowcaseKind.Line,
    val yScale: ShowcaseScale = ShowcaseScale.Linear,
    val palette: ShowcasePalette = ShowcasePalette.Dark,
    val revision: Int = 0,
) {
    val effectiveScaleLabel: String
        get() = if (kind.isCartesian) yScale.label else "N/A"

    fun specKey(): SpecKey = SpecKey(
        kind = kind,
        yScale = if (kind.isCartesian) yScale else ShowcaseScale.Linear,
        revision = revision,
    )

    fun toggleScale(): ShowcaseConfig =
        if (kind.isCartesian) copy(yScale = yScale.toggled()) else this

    fun nextRevision(): ShowcaseConfig = copy(revision = revision + 1)

    fun resetRevision(): ShowcaseConfig = copy(revision = 0)
}
