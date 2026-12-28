/// Immutable decoded model and wire codecs for `nv.res.chart_spec`, backed by the generated
/// [NvChartSpec] validator/streaming decoder and `nativeview_host` [Xxh64Hasher].
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64, Xxh64Hasher;

import 'palette.dart';
import 'nv_chart_spec.generated.dart';

part 'spec_collector.dart';

const int chartAxisX = 0;
const int chartAxisY = 1;
const int chartAxisXTitle = 2;
const int chartAxisYTitle = 3;
const int chartAxisY2 = 4;
const int chartAxisY2Title = 5;
const int chartAxisCenterMetric = 6;
const int chartAxisCenterLabel = 7;

const int chartFlagHorizontal = 1 << 0;
const int chartFlagShowGrid = 1 << 1;
const int chartFlagShowAxes = 1 << 2;
const int chartFlagShowLegend = 1 << 3;
const int chartFlagHasYMin = 1 << 4;
const int chartFlagHasYMax = 1 << 5;
const int chartFlagShowBarLabels = 1 << 6;
const int chartFlagHasY2Min = 1 << 7;
const int chartFlagHasY2Max = 1 << 8;
const int chartFlagShowCrosshair = 1 << 9;
const int allChartFlags = (1 << 10) - 1;

// Wire opcodes matching `packages/modules/charts/src/flat/encode.rs` & `nv_chart_spec.generated.dart`.
const int opChartSecondaryAxis = 8;
const int opChartPieConfig = 9;
const int opChartPointColor = 10;
const double maxPieInnerRadiusRatio = 0.95;
const double maxPiePaddingAngle = 45.0;

const int maxChartSeries = 256;
const int maxTreemapGroups = 256;
const int maxAxisLabels = 4096;
const int maxHeatmapDim = 1024;
const int maxChartLabelBytes = 256;
const int maxHeatmapLabelBytes = 128;

const int seriesFlagAreaFill = 1 << 0;
const int seriesFlagDashed = 1 << 1;
const int seriesFlagSmooth = 1 << 2;
const int seriesFlagSecondaryAxis = 1 << 3;
const int allSeriesFlags = 0x7F;
const int refLineFlagDashed = 1 << 0;
const int allRefLineFlags = refLineFlagDashed;
const int tileFlagHatched = 1 << 0;
const int allTileFlags = tileFlagHatched;

enum NvChartKind {
  bar, stackedBar, line, area, sparkline, treemap, heatmap, pie, donut, composed;

  static NvChartKind? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NvChartAxisScale {
  linear,
  log10;

  static NvChartAxisScale? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NvChartAxisFormat {
  auto,
  number,
  percent,
  durationNs,
  bytes;

  static NvChartAxisFormat? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NvChartTreemapWeighting {
  raw,
  sqrt,
  equal;

  static NvChartTreemapWeighting? fromWire(int raw) =>
      raw >= 0 && raw < values.length ? values[raw] : null;
}

/// Identifies one selectable chart element: `(groupIdx, itemIdx)` for treemaps or
/// `(row, col)` for heatmaps.
final class NvChartSelection {
  const NvChartSelection(this.groupIdx, this.itemIdx);

  final int groupIdx;
  final int itemIdx;

  @override
  bool operator ==(Object other) =>
      other is NvChartSelection && other.groupIdx == groupIdx && other.itemIdx == itemIdx;

  @override
  int get hashCode => Object.hash(groupIdx, itemIdx);

  @override
  String toString() => 'NvChartSelection($groupIdx, $itemIdx)';
}

final class NvChartDataPoint {
  const NvChartDataPoint({required this.x, required this.y, this.label = '', this.colorSlot});
  final double x;
  final double y;
  final String label;
  final NvChartColorSlot? colorSlot;
}

final class NvChartSeries {
  const NvChartSeries({
    this.name = '',
    this.colorSlot = NvChartColorSlot.series0,
    this.areaFill = false,
    this.dashed = false,
    this.smooth = false,
    this.secondaryAxis = false,
    this.seriesKind = 0,
    this.points = const <NvChartDataPoint>[],
  });
  final String name;
  final NvChartColorSlot colorSlot;
  final bool areaFill;
  final bool dashed;
  final bool smooth;
  final bool secondaryAxis;
  final int seriesKind;
  final List<NvChartDataPoint> points;

  bool get isBarInComposed => seriesKind == 1 || seriesKind == 2;
  bool get isStackedBarInComposed => seriesKind == 2;
}

final class NvChartReferenceLine {
  const NvChartReferenceLine({
    this.axis = chartAxisY,
    required this.value,
    this.colorSlot = NvChartColorSlot.threshold,
    this.dashed = false,
    this.label = '',
  });
  final int axis;
  final double value;
  final NvChartColorSlot colorSlot;
  final bool dashed;
  final String label;
}

final class NvChartTreemapItem {
  const NvChartTreemapItem({
    required this.label,
    this.detail = '',
    required this.weight,
    this.colorSlot = NvChartColorSlot.series0,
    this.hatched = false,
  });
  final String label;
  final String detail;
  final double weight;
  final NvChartColorSlot colorSlot;
  final bool hatched;
}

final class NvChartTreemapGroup {
  const NvChartTreemapGroup({
    this.label = '',
    this.colorSlot = NvChartColorSlot.series0,
    this.items = const <NvChartTreemapItem>[],
  });
  final String label;
  final NvChartColorSlot colorSlot;
  final List<NvChartTreemapItem> items;
}

final class NvChartHeatmapCell {
  const NvChartHeatmapCell({
    required this.row,
    required this.col,
    required this.value,
    this.colorSlot = NvChartColorSlot.series0,
    this.label = '',
  });
  final int row;
  final int col;
  final double value;
  final NvChartColorSlot colorSlot;
  final String label;
}

/// Decoded `nv.res.chart_spec` flat binary operation stream.
final class NvChartSpecData {
  const NvChartSpecData({
    this.contentHash = Key64.zero,
    required this.kind,
    this.horizontal = false,
    this.showGrid = true,
    this.showAxes = true,
    this.showLegend = false,
    this.showBarLabels = false,
    this.showCrosshair = false,
    this.yScale = NvChartAxisScale.linear,
    this.yFormat = NvChartAxisFormat.auto,
    this.weighting = NvChartTreemapWeighting.sqrt,
    this.yMin,
    this.yMax,
    this.y2Scale = NvChartAxisScale.linear,
    this.y2Format = NvChartAxisFormat.auto,
    this.y2Min,
    this.y2Max,
    this.hasPieConfig = false,
    this.innerRadiusRatio = 0.0,
    this.paddingAngle = 0.0,
    this.centerMetric = '',
    this.centerLabel = '',
    this.xTitle = '',
    this.yTitle = '',
    this.y2Title = '',
    this.xLabels = const <String>[],
    this.yLabels = const <String>[],
    this.series = const <NvChartSeries>[],
    this.referenceLines = const <NvChartReferenceLine>[],
    this.treemapGroups = const <NvChartTreemapGroup>[],
    this.heatmapCells = const <NvChartHeatmapCell>[],
  });

  final Key64 contentHash;
  final NvChartKind kind;
  final bool horizontal;
  final bool showGrid;
  final bool showAxes;
  final bool showLegend;
  final bool showBarLabels;
  final bool showCrosshair;
  final NvChartAxisScale yScale;
  final NvChartAxisFormat yFormat;
  final NvChartTreemapWeighting weighting;
  final double? yMin;
  final double? yMax;
  final NvChartAxisScale y2Scale;
  final NvChartAxisFormat y2Format;
  final double? y2Min;
  final double? y2Max;
  final bool hasPieConfig;
  final double innerRadiusRatio;
  final double paddingAngle;
  final String centerMetric;
  final String centerLabel;
  final String xTitle;
  final String yTitle;
  final String y2Title;
  final List<String> xLabels;
  final List<String> yLabels;
  final List<NvChartSeries> series;
  final List<NvChartReferenceLine> referenceLines;
  final List<NvChartTreemapGroup> treemapGroups;
  final List<NvChartHeatmapCell> heatmapCells;

  /// Strictly validates XXH64 `contentHash`, generated wire grammar, enums, and bounds before
  /// materializing a [NvChartSpecData], returning `null` on any corruption.
  static NvChartSpecData? decode(Uint8List bytes) {
    final len = bytes.lengthInBytes;
    if (len < NvChartSpec.headerSize || (len & 3) != 0) {
      return null;
    }
    final view = ByteData.sublistView(bytes);
    if (NvChartKind.fromWire(view.getUint32(12, Endian.little)) == null ||
        (view.getUint32(16, Endian.little) & ~allChartFlags) != 0 ||
        NvChartAxisScale.fromWire(view.getUint32(20, Endian.little)) == null ||
        NvChartAxisFormat.fromWire(view.getUint32(24, Endian.little)) == null ||
        NvChartTreemapWeighting.fromWire(view.getUint32(28, Endian.little)) == null) {
      return null;
    }
    final expectedHash = Key64(view.getUint32(4, Endian.little), view.getUint32(8, Endian.little));
    final actualHash = (Xxh64Hasher()..update(bytes, 12, len)).digest();
    if (actualHash != expectedHash) {
      return null;
    }
    if (NvChartSpec.validateView(view) != null) {
      return null;
    }
    final collector = _SpecCollector();
    NvChartSpec.streamValidatedView(view, collector);
    return collector.failed ? null : collector.build();
  }

  /// Returns `true` when any series, reference line, title, or bound targets the secondary Y2 axis.
  bool get hasSecondaryYAxis =>
      series.any((s) => s.secondaryAxis) ||
      referenceLines.any((r) => r.axis == chartAxisY2) ||
      y2Title.isNotEmpty ||
      y2Min != null ||
      y2Max != null;

  /// Encodes this spec into a canonical `nv.res.chart_spec` flat word stream with valid XXH64 hash.
  /// Throws [ArgumentError] on any wire-spec violation matching `ChartSpec::write_words`.
  Uint8List encode() {
    if (series.length > maxChartSeries) throw ArgumentError.value(series.length, 'series', 'exceeds $maxChartSeries');
    if (treemapGroups.length > maxTreemapGroups) {
      throw ArgumentError.value(treemapGroups.length, 'treemapGroups', 'exceeds $maxTreemapGroups');
    }
    if (xLabels.length > maxAxisLabels) throw ArgumentError.value(xLabels.length, 'xLabels', 'exceeds $maxAxisLabels');
    if (yLabels.length > maxAxisLabels) throw ArgumentError.value(yLabels.length, 'yLabels', 'exceeds $maxAxisLabels');

    final words = <int>[];
    final scratch = ByteData(4);
    void putU32(int v) => words.add(v & 0xFFFFFFFF);
    void putF32(double v, String field, {bool nonNegative = false}) {
      if (!v.isFinite || (nonNegative && v < 0.0)) {
        throw ArgumentError.value(v, field, nonNegative ? 'must be finite and >= 0' : 'must be finite');
      }
      scratch.setFloat32(0, v, Endian.little);
      if (!scratch.getFloat32(0, Endian.little).isFinite) {
        throw ArgumentError.value(v, field, 'overflows finite f32');
      }
      words.add(scratch.getUint32(0, Endian.little));
    }

    void putStr(String s, int maxBytes, String field) {
      final raw = utf8.encode(s);
      if (raw.length > maxBytes) {
        throw ArgumentError.value(raw.length, field, 'UTF-8 byte length exceeds $maxBytes');
      }
      putU32(raw.length);
      for (var i = 0; i < raw.length; i += 4) {
        var w = 0;
        for (var j = 0; j < 4 && i + j < raw.length; j++) {
          w |= raw[i + j] << (j * 8);
        }
        putU32(w);
      }
    }

    var flags = 0;
    if (horizontal) flags |= chartFlagHorizontal;
    if (showGrid) flags |= chartFlagShowGrid;
    if (showAxes) flags |= chartFlagShowAxes;
    if (showLegend) flags |= chartFlagShowLegend;
    if (showBarLabels) flags |= chartFlagShowBarLabels;
    if (showCrosshair) flags |= chartFlagShowCrosshair;
    if (yMin != null) flags |= chartFlagHasYMin;
    if (yMax != null) flags |= chartFlagHasYMax;
    if (y2Min != null) flags |= chartFlagHasY2Min;
    if (y2Max != null) flags |= chartFlagHasY2Max;

    putU32(0);
    putU32(0);
    putU32(0);
    putU32(kind.index);
    putU32(flags);
    putU32(yScale.index);
    putU32(yFormat.index);
    putU32(weighting.index);
    putF32(yMin ?? 0.0, 'yMin');
    putF32(yMax ?? 0.0, 'yMax');

    var ops = 0;
    void countOp() {
      if (++ops > NvChartSpec.maxChartOps) {
        throw ArgumentError.value(ops, 'ops', 'exceeds ${NvChartSpec.maxChartOps}');
      }
    }

    void emitAxisLabel(int axis, int idx, String label) {
      countOp();
      putU32(NvChartSpec.opAxisLabel);
      putU32(axis);
      putU32(idx);
      putStr(label, maxChartLabelBytes, 'axisLabel');
    }

    if (xTitle.isNotEmpty) emitAxisLabel(chartAxisXTitle, 0, xTitle);
    if (yTitle.isNotEmpty) emitAxisLabel(chartAxisYTitle, 0, yTitle);
    if (y2Title.isNotEmpty) emitAxisLabel(chartAxisY2Title, 0, y2Title);
    if (centerMetric.isNotEmpty) emitAxisLabel(chartAxisCenterMetric, 0, centerMetric);
    if (centerLabel.isNotEmpty) emitAxisLabel(chartAxisCenterLabel, 0, centerLabel);
    if (y2Scale != NvChartAxisScale.linear || y2Format != NvChartAxisFormat.auto || y2Min != null || y2Max != null) {
      countOp();
      putU32(opChartSecondaryAxis);
      putU32(y2Scale.index);
      putU32(y2Format.index);
      putF32(y2Min ?? 0.0, 'y2Min');
      putF32(y2Max ?? 0.0, 'y2Max');
    }
    if (hasPieConfig || innerRadiusRatio != 0.0 || paddingAngle != 0.0) {
      if (!innerRadiusRatio.isFinite || innerRadiusRatio < 0.0 || innerRadiusRatio > maxPieInnerRadiusRatio) {
        throw ArgumentError.value(innerRadiusRatio, 'innerRadiusRatio', 'must be 0.0..=$maxPieInnerRadiusRatio');
      }
      if (!paddingAngle.isFinite || paddingAngle < 0.0 || paddingAngle > maxPiePaddingAngle) {
        throw ArgumentError.value(paddingAngle, 'paddingAngle', 'must be 0.0..=$maxPiePaddingAngle');
      }
      countOp();
      putU32(opChartPieConfig);
      putF32(innerRadiusRatio, 'innerRadiusRatio', nonNegative: true);
      putF32(paddingAngle, 'paddingAngle', nonNegative: true);
    }
    for (var i = 0; i < xLabels.length; i++) {
      emitAxisLabel(chartAxisX, i, xLabels[i]);
    }
    for (var i = 0; i < yLabels.length; i++) {
      emitAxisLabel(chartAxisY, i, yLabels[i]);
    }
    for (var si = 0; si < series.length; si++) {
      final s = series[si];
      var sFlags = 0;
      if (s.areaFill) sFlags |= seriesFlagAreaFill;
      if (s.dashed) sFlags |= seriesFlagDashed;
      if (s.smooth) sFlags |= seriesFlagSmooth;
      if (s.secondaryAxis) sFlags |= seriesFlagSecondaryAxis;
      sFlags |= (s.seriesKind & 0x7) << 4;
      countOp();
      putU32(NvChartSpec.opSeriesMeta);
      putU32(si);
      putU32(s.colorSlot.index);
      putU32(sFlags);
      putStr(s.name, maxChartLabelBytes, 'series.name');
      for (var pi = 0; pi < s.points.length; pi++) {
        final pt = s.points[pi];
        countOp();
        putU32(NvChartSpec.opDataPoint);
        putU32(si);
        putF32(pt.x, 'point.x');
        putF32(pt.y, 'point.y');
        putStr(pt.label, maxChartLabelBytes, 'point.label');
        if (pt.colorSlot != null) {
          countOp();
          putU32(opChartPointColor);
          putU32(si);
          putU32(pi);
          putU32(pt.colorSlot!.index);
        }
      }
    }
    for (final r in referenceLines) {
      if (r.axis != chartAxisX && r.axis != chartAxisY && r.axis != chartAxisY2) {
        throw ArgumentError.value(r.axis, 'referenceLine.axis', 'must be X, Y, or Y2');
      }
      countOp();
      putU32(NvChartSpec.opReferenceLine);
      putU32(r.axis);
      putF32(r.value, 'referenceLine.value');
      putU32(r.colorSlot.index);
      putU32(r.dashed ? refLineFlagDashed : 0);
      putStr(r.label, maxChartLabelBytes, 'referenceLine.label');
    }
    for (var gi = 0; gi < treemapGroups.length; gi++) {
      final g = treemapGroups[gi];
      countOp();
      putU32(NvChartSpec.opTreemapGroup);
      putU32(gi);
      putU32(g.colorSlot.index);
      putU32(0);
      putStr(g.label, maxChartLabelBytes, 'treemapGroup.label');
      for (final item in g.items) {
        countOp();
        putU32(NvChartSpec.opTreemapTile);
        putU32(gi);
        putF32(item.weight, 'treemapTile.weight', nonNegative: true);
        putU32(item.colorSlot.index);
        putU32(item.hatched ? tileFlagHatched : 0);
        putStr(item.label, maxChartLabelBytes, 'treemapTile.label');
        putStr(item.detail, maxChartLabelBytes, 'treemapTile.detail');
      }
    }
    for (final c in heatmapCells) {
      if (c.row < 0 || c.row >= maxHeatmapDim) throw ArgumentError.value(c.row, 'heatmapCell.row', 'must be 0..<1024');
      if (c.col < 0 || c.col >= maxHeatmapDim) throw ArgumentError.value(c.col, 'heatmapCell.col', 'must be 0..<1024');
      countOp();
      putU32(NvChartSpec.opHeatmapCell);
      putU32(c.row);
      putU32(c.col);
      putF32(c.value, 'heatmapCell.value');
      putU32(c.colorSlot.index);
      putU32(0);
      putStr(c.label, maxHeatmapLabelBytes, 'heatmapCell.label');
    }

    words[0] = ops;
    final out = Uint8List(words.length * 4);
    final view = ByteData.sublistView(out);
    for (var i = 0; i < words.length; i++) {
      view.setUint32(i * 4, words[i], Endian.little);
    }
    final hash = (Xxh64Hasher()..update(out, 12, out.length)).digest();
    view.setUint32(4, hash.lo, Endian.little);
    view.setUint32(8, hash.hi, Endian.little);
    return out;
  }
}
