/// Immutable state, palette presets, and labels for the web-safe Flutter charts showcase.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Canonical ordered list of all 10 [NvChartKind] visualizations matching `charts/example/src/state.rs`.
const List<NvChartKind> allChartKinds = <NvChartKind>[
  NvChartKind.line,
  NvChartKind.area,
  NvChartKind.bar,
  NvChartKind.stackedBar,
  NvChartKind.sparkline,
  NvChartKind.treemap,
  NvChartKind.heatmap,
  NvChartKind.pie,
  NvChartKind.donut,
  NvChartKind.composed,
];

extension ChartKindShowcaseMeta on NvChartKind {
  String get label => switch (this) {
        NvChartKind.line => 'Line',
        NvChartKind.area => 'Area',
        NvChartKind.bar => 'Bar',
        NvChartKind.stackedBar => 'StackedBar',
        NvChartKind.sparkline => 'Sparkline',
        NvChartKind.treemap => 'Treemap',
        NvChartKind.heatmap => 'Heatmap',
        NvChartKind.pie => 'Pie',
        NvChartKind.donut => 'Donut',
        NvChartKind.composed => 'Composed',
      };

  String get keyName => switch (this) {
        NvChartKind.line => 'kind-btn-line',
        NvChartKind.area => 'kind-btn-area',
        NvChartKind.bar => 'kind-btn-bar',
        NvChartKind.stackedBar => 'kind-btn-stacked-bar',
        NvChartKind.sparkline => 'kind-btn-sparkline',
        NvChartKind.treemap => 'kind-btn-treemap',
        NvChartKind.heatmap => 'kind-btn-heatmap',
        NvChartKind.pie => 'kind-btn-pie',
        NvChartKind.donut => 'kind-btn-donut',
        NvChartKind.composed => 'kind-btn-composed',
      };

  String get title => switch (this) {
        NvChartKind.line => 'Request Throughput (Linear / Log10)',
        NvChartKind.area => 'Cumulative Traffic Volume',
        NvChartKind.bar => 'Regional Throughput Comparison',
        NvChartKind.stackedBar => 'Service Latency Breakdown',
        NvChartKind.sparkline => 'Frame Pacing Trend',
        NvChartKind.treemap => 'Workspace Module Footprint',
        NvChartKind.heatmap => 'Host Latency Matrix',
        NvChartKind.pie => 'Traffic Distribution',
        NvChartKind.donut => 'Plan Revenue Split',
        NvChartKind.composed => 'Orders & Conversion Rate',
      };

  String get subtitle => switch (this) {
        NvChartKind.line =>
          'Solid and dashed multi-series polyline spanning two orders of magnitude with SLA threshold.',
        NvChartKind.area =>
          'Translucent filled multi-series area chart with gridlines, axes, legend, and target threshold.',
        NvChartKind.bar =>
          'Grouped two-series regional bar comparison with reference cap line and axis labels.',
        NvChartKind.stackedBar =>
          'Three-series stacked latency breakdown across batches with budget marker.',
        NvChartKind.sparkline =>
          'Compact inline trendline series without axes or legend chrome.',
        NvChartKind.treemap =>
          'Two-level squarified treemap with grouped tiles, KB details, and diagonal hatching.',
        NvChartKind.heatmap =>
          '2D latency intensity matrix with host columns, kind rows, and annotated cells.',
        NvChartKind.pie => 'Polar pie chart with proportional slices.',
        NvChartKind.donut => 'Polar donut chart with cutout and center metric.',
        NvChartKind.composed => 'Mixed bars and lines with dual left/right Y-axes.',
      };

  bool get supportsYScale => switch (this) {
        NvChartKind.line || NvChartKind.area || NvChartKind.bar || NvChartKind.stackedBar || NvChartKind.composed => true,
        NvChartKind.sparkline || NvChartKind.treemap || NvChartKind.heatmap || NvChartKind.pie || NvChartKind.donut => false,
      };
}

extension AxisScaleShowcaseMeta on NvChartAxisScale {
  String get label => switch (this) {
        NvChartAxisScale.linear => 'Linear',
        NvChartAxisScale.log10 => 'Log10',
      };

  String get keyName => switch (this) {
        NvChartAxisScale.linear => 'scale-btn-linear',
        NvChartAxisScale.log10 => 'scale-btn-log10',
      };
}

/// Color palette presets selectable in the showcase toolbar (`Dark`, `Light`, `Ocean`).
enum ChartPalettePreset {
  dark('Dark', 'palette-btn-dark', Color(0xFF18181B)),
  light('Light', 'palette-btn-light', Color(0xFFF4F4F5)),
  ocean('Ocean', 'palette-btn-ocean', Color(0xFF0F2942));

  const ChartPalettePreset(this.label, this.keyName, this.swatchColor);

  final String label;
  final String keyName;
  final Color swatchColor;

  /// Deep-navy high-contrast custom palette matching `charts/example/src/state.rs`.
  static final NvChartPalette oceanPalette = NvChartPalette(
    bg: _rgba(0x08, 0x18, 0x2A),
    surface: _rgba(0x0F, 0x29, 0x42),
    grid: _rgba(0x7D, 0xD3, 0xFC, 0x33),
    axis: _rgba(0x38, 0xBD, 0xF8),
    text: _rgba(0xE0, 0xF2, 0xFE),
    textMuted: _rgba(0x7D, 0xD3, 0xFC),
    focus: _rgba(0xFB, 0xBF, 0x24),
    threshold: _rgba(0xF4, 0x3F, 0x5E),
    series: List<int>.unmodifiable(<int>[
      _rgba(0x22, 0xD3, 0xEE),
      _rgba(0xFB, 0x92, 0x3C),
      _rgba(0xA3, 0xE6, 0x35),
      _rgba(0xE8, 0x79, 0xF9),
      _rgba(0xF4, 0x3F, 0x5E),
      _rgba(0x94, 0xA3, 0xB8),
    ]),
  );

  NvChartPalette get palette => switch (this) {
        ChartPalettePreset.dark => NvChartPalette.defaultDark,
        ChartPalettePreset.light => NvChartPalette.defaultLight,
        ChartPalettePreset.ocean => oceanPalette,
      };
}

/// Telemetry extracted from an encoded `nv.res.chart_spec` resource.
final class ChartSpecMetrics {
  const ChartSpecMetrics({
    required this.pointCount,
    required this.byteCount,
  });

  final int pointCount;
  final int byteCount;

  @override
  bool operator ==(Object other) =>
      other is ChartSpecMetrics && other.pointCount == pointCount && other.byteCount == byteCount;

  @override
  int get hashCode => Object.hash(pointCount, byteCount);
}

/// Immutable configuration driving the Flutter charts showcase stage.
final class ChartsShowcaseConfig {
  const ChartsShowcaseConfig({
    this.kind = NvChartKind.line,
    this.yScale = NvChartAxisScale.linear,
    this.palette = ChartPalettePreset.dark,
    this.revision = 0,
    this.selected,
  });

  static const Size defaultStageSize = Size(718, 280);

  final NvChartKind kind;
  final NvChartAxisScale yScale;
  final ChartPalettePreset palette;
  final int revision;
  final NvChartSelection? selected;

  bool sameSpecAs(ChartsShowcaseConfig other) =>
      kind == other.kind && yScale == other.yScale && revision == other.revision;

  ChartsShowcaseConfig copyWith({
    NvChartKind? kind,
    NvChartAxisScale? yScale,
    ChartPalettePreset? palette,
    int? revision,
    NvChartSelection? selected,
    bool clearSelection = false,
  }) =>
      ChartsShowcaseConfig(
        kind: kind ?? this.kind,
        yScale: yScale ?? this.yScale,
        palette: palette ?? this.palette,
        revision: revision ?? this.revision,
        selected: clearSelection ? null : (selected ?? this.selected),
      );

  @override
  bool operator ==(Object other) =>
      other is ChartsShowcaseConfig &&
      other.kind == kind &&
      other.yScale == yScale &&
      other.palette == palette &&
      other.revision == revision &&
      other.selected == selected;

  @override
  int get hashCode => Object.hash(kind, yScale, palette, revision, selected);
}
