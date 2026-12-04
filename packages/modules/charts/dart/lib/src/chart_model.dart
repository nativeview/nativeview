/// Immutable decoded model and wire codecs for `nve.res.chart_spec`, backed by the generated
/// [NveChartSpec] validator/streaming decoder and `nve_host` [Xxh64Hasher].
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:nve_host/nve_host.dart' show Key64, Xxh64Hasher;

import 'chart_palette.dart';
import 'nve_chart_spec.generated.dart';

const int chartAxisX = 0;
const int chartAxisY = 1;
const int chartAxisXTitle = 2;
const int chartAxisYTitle = 3;

const int chartFlagHorizontal = 1 << 0;
const int chartFlagShowGrid = 1 << 1;
const int chartFlagShowAxes = 1 << 2;
const int chartFlagShowLegend = 1 << 3;
const int chartFlagHasYMin = 1 << 4;
const int chartFlagHasYMax = 1 << 5;
const int allChartFlags = chartFlagHorizontal |
    chartFlagShowGrid |
    chartFlagShowAxes |
    chartFlagShowLegend |
    chartFlagHasYMin |
    chartFlagHasYMax;

const int maxChartSeries = 256;
const int maxTreemapGroups = 256;
const int maxAxisLabels = 4096;
const int maxHeatmapDim = 1024;
const int maxChartLabelBytes = 256;
const int maxHeatmapLabelBytes = 128;

const int seriesFlagAreaFill = 1 << 0;
const int seriesFlagDashed = 1 << 1;
const int allSeriesFlags = seriesFlagAreaFill | seriesFlagDashed;
const int refLineFlagDashed = 1 << 0;
const int allRefLineFlags = refLineFlagDashed;
const int tileFlagHatched = 1 << 0;
const int allTileFlags = tileFlagHatched;

enum NveChartKind {
  bar,
  stackedBar,
  line,
  area,
  sparkline,
  treemap,
  heatmap;

  static NveChartKind? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NveChartAxisScale {
  linear,
  log10;

  static NveChartAxisScale? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NveChartAxisFormat {
  auto,
  number,
  percent,
  durationNs,
  bytes;

  static NveChartAxisFormat? fromWire(int raw) => raw >= 0 && raw < values.length ? values[raw] : null;
}

enum NveChartTreemapWeighting {
  raw,
  sqrt,
  equal;

  static NveChartTreemapWeighting? fromWire(int raw) =>
      raw >= 0 && raw < values.length ? values[raw] : null;
}

/// Identifies one selectable chart element: `(groupIdx, itemIdx)` for treemaps or
/// `(row, col)` for heatmaps.
final class NveChartSelection {
  const NveChartSelection(this.groupIdx, this.itemIdx);

  final int groupIdx;
  final int itemIdx;

  @override
  bool operator ==(Object other) =>
      other is NveChartSelection && other.groupIdx == groupIdx && other.itemIdx == itemIdx;

  @override
  int get hashCode => Object.hash(groupIdx, itemIdx);

  @override
  String toString() => 'NveChartSelection($groupIdx, $itemIdx)';
}

final class NveChartDataPoint {
  const NveChartDataPoint({required this.x, required this.y, this.label = ''});
  final double x;
  final double y;
  final String label;
}

final class NveChartSeries {
  const NveChartSeries({
    this.name = '',
    this.colorSlot = NveChartColorSlot.series0,
    this.areaFill = false,
    this.dashed = false,
    this.points = const <NveChartDataPoint>[],
  });
  final String name;
  final NveChartColorSlot colorSlot;
  final bool areaFill;
  final bool dashed;
  final List<NveChartDataPoint> points;
}

final class NveChartReferenceLine {
  const NveChartReferenceLine({
    this.axis = chartAxisY,
    required this.value,
    this.colorSlot = NveChartColorSlot.threshold,
    this.dashed = false,
    this.label = '',
  });
  final int axis;
  final double value;
  final NveChartColorSlot colorSlot;
  final bool dashed;
  final String label;
}

final class NveChartTreemapItem {
  const NveChartTreemapItem({
    required this.label,
    this.detail = '',
    required this.weight,
    this.colorSlot = NveChartColorSlot.series0,
    this.hatched = false,
  });
  final String label;
  final String detail;
  final double weight;
  final NveChartColorSlot colorSlot;
  final bool hatched;
}

final class NveChartTreemapGroup {
  const NveChartTreemapGroup({
    this.label = '',
    this.colorSlot = NveChartColorSlot.series0,
    this.items = const <NveChartTreemapItem>[],
  });
  final String label;
  final NveChartColorSlot colorSlot;
  final List<NveChartTreemapItem> items;
}

final class NveChartHeatmapCell {
  const NveChartHeatmapCell({
    required this.row,
    required this.col,
    required this.value,
    this.colorSlot = NveChartColorSlot.series0,
    this.label = '',
  });
  final int row;
  final int col;
  final double value;
  final NveChartColorSlot colorSlot;
  final String label;
}

/// Decoded `nve.res.chart_spec` flat binary operation stream.
final class NveChartSpecData {
  const NveChartSpecData({
    this.contentHash = Key64.zero,
    required this.kind,
    this.horizontal = false,
    this.showGrid = true,
    this.showAxes = true,
    this.showLegend = false,
    this.yScale = NveChartAxisScale.linear,
    this.yFormat = NveChartAxisFormat.auto,
    this.weighting = NveChartTreemapWeighting.sqrt,
    this.yMin,
    this.yMax,
    this.xTitle = '',
    this.yTitle = '',
    this.xLabels = const <String>[],
    this.yLabels = const <String>[],
    this.series = const <NveChartSeries>[],
    this.referenceLines = const <NveChartReferenceLine>[],
    this.treemapGroups = const <NveChartTreemapGroup>[],
    this.heatmapCells = const <NveChartHeatmapCell>[],
  });

  final Key64 contentHash;
  final NveChartKind kind;
  final bool horizontal;
  final bool showGrid;
  final bool showAxes;
  final bool showLegend;
  final NveChartAxisScale yScale;
  final NveChartAxisFormat yFormat;
  final NveChartTreemapWeighting weighting;
  final double? yMin;
  final double? yMax;
  final String xTitle;
  final String yTitle;
  final List<String> xLabels;
  final List<String> yLabels;
  final List<NveChartSeries> series;
  final List<NveChartReferenceLine> referenceLines;
  final List<NveChartTreemapGroup> treemapGroups;
  final List<NveChartHeatmapCell> heatmapCells;

  /// Strictly validates XXH64 `contentHash`, generated wire grammar, enums, and bounds before
  /// materializing a [NveChartSpecData], returning `null` on any corruption.
  static NveChartSpecData? decode(Uint8List bytes) {
    final len = bytes.lengthInBytes;
    if (len < NveChartSpec.headerSize || (len & 3) != 0) {
      return null;
    }
    final view = ByteData.sublistView(bytes);
    if (NveChartKind.fromWire(view.getUint32(12, Endian.little)) == null ||
        (view.getUint32(16, Endian.little) & ~allChartFlags) != 0 ||
        NveChartAxisScale.fromWire(view.getUint32(20, Endian.little)) == null ||
        NveChartAxisFormat.fromWire(view.getUint32(24, Endian.little)) == null ||
        NveChartTreemapWeighting.fromWire(view.getUint32(28, Endian.little)) == null) {
      return null;
    }
    final expectedHash = Key64(view.getUint32(4, Endian.little), view.getUint32(8, Endian.little));
    final actualHash = (Xxh64Hasher()..update(bytes, 12, len)).digest();
    if (actualHash != expectedHash) {
      return null;
    }
    if (NveChartSpec.validateView(view) != null) {
      return null;
    }
    final collector = _SpecCollector();
    NveChartSpec.streamValidatedView(view, collector);
    return collector.failed ? null : collector.build();
  }

  /// Encodes this spec into a canonical `nve.res.chart_spec` flat word stream with valid XXH64 hash.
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
    if (yMin != null) flags |= chartFlagHasYMin;
    if (yMax != null) flags |= chartFlagHasYMax;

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
      if (++ops > NveChartSpec.maxChartOps) {
        throw ArgumentError.value(ops, 'ops', 'exceeds ${NveChartSpec.maxChartOps}');
      }
    }

    void emitAxisLabel(int axis, int idx, String label) {
      countOp();
      putU32(NveChartSpec.opAxisLabel);
      putU32(axis);
      putU32(idx);
      putStr(label, maxChartLabelBytes, 'axisLabel');
    }

    if (xTitle.isNotEmpty) emitAxisLabel(chartAxisXTitle, 0, xTitle);
    if (yTitle.isNotEmpty) emitAxisLabel(chartAxisYTitle, 0, yTitle);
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
      countOp();
      putU32(NveChartSpec.opSeriesMeta);
      putU32(si);
      putU32(s.colorSlot.index);
      putU32(sFlags);
      putStr(s.name, maxChartLabelBytes, 'series.name');
      for (final pt in s.points) {
        countOp();
        putU32(NveChartSpec.opDataPoint);
        putU32(si);
        putF32(pt.x, 'point.x');
        putF32(pt.y, 'point.y');
        putStr(pt.label, maxChartLabelBytes, 'point.label');
      }
    }
    for (final r in referenceLines) {
      if (r.axis < 0 || r.axis > chartAxisY) throw ArgumentError.value(r.axis, 'referenceLine.axis', 'must be 0..1');
      countOp();
      putU32(NveChartSpec.opReferenceLine);
      putU32(r.axis);
      putF32(r.value, 'referenceLine.value');
      putU32(r.colorSlot.index);
      putU32(r.dashed ? refLineFlagDashed : 0);
      putStr(r.label, maxChartLabelBytes, 'referenceLine.label');
    }
    for (var gi = 0; gi < treemapGroups.length; gi++) {
      final g = treemapGroups[gi];
      countOp();
      putU32(NveChartSpec.opTreemapGroup);
      putU32(gi);
      putU32(g.colorSlot.index);
      putU32(0);
      putStr(g.label, maxChartLabelBytes, 'treemapGroup.label');
      for (final item in g.items) {
        countOp();
        putU32(NveChartSpec.opTreemapTile);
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
      putU32(NveChartSpec.opHeatmapCell);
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

final class _MutableSeries {
  _MutableSeries(this.colorSlot);
  String name = '';
  NveChartColorSlot colorSlot;
  bool areaFill = false;
  bool dashed = false;
  final List<NveChartDataPoint> points = <NveChartDataPoint>[];
}

final class _MutableGroup {
  _MutableGroup(this.colorSlot);
  String label = '';
  NveChartColorSlot colorSlot;
  final List<NveChartTreemapItem> items = <NveChartTreemapItem>[];
}

final class _SpecCollector implements NveChartSpecSink {
  bool failed = false;
  Key64 contentHash = Key64.zero;
  NveChartKind kind = NveChartKind.bar;
  bool horizontal = false;
  bool showGrid = false;
  bool showAxes = false;
  bool showLegend = false;
  NveChartAxisScale yScale = NveChartAxisScale.linear;
  NveChartAxisFormat yFormat = NveChartAxisFormat.auto;
  NveChartTreemapWeighting weighting = NveChartTreemapWeighting.sqrt;
  double? yMin;
  double? yMax;
  String xTitle = '';
  String yTitle = '';
  final List<String> xLabels = <String>[];
  final List<String> yLabels = <String>[];
  final List<_MutableSeries> series = <_MutableSeries>[];
  final List<NveChartReferenceLine> referenceLines = <NveChartReferenceLine>[];
  final List<_MutableGroup> groups = <_MutableGroup>[];
  final List<NveChartHeatmapCell> heatmapCells = <NveChartHeatmapCell>[];

  @override
  void onHeader(
    int hashLo,
    int hashHi,
    int rawKind,
    int flags,
    int rawScale,
    int rawFmt,
    int rawW,
    double rawYMin,
    double rawYMax,
  ) {
    final k = NveChartKind.fromWire(rawKind);
    final s = NveChartAxisScale.fromWire(rawScale);
    final f = NveChartAxisFormat.fromWire(rawFmt);
    final w = NveChartTreemapWeighting.fromWire(rawW);
    if (k == null || s == null || f == null || w == null || (flags & ~allChartFlags) != 0) {
      failed = true;
      return;
    }
    contentHash = Key64(hashLo, hashHi);
    kind = k;
    horizontal = (flags & chartFlagHorizontal) != 0;
    showGrid = (flags & chartFlagShowGrid) != 0;
    showAxes = (flags & chartFlagShowAxes) != 0;
    showLegend = (flags & chartFlagShowLegend) != 0;
    yScale = s;
    yFormat = f;
    weighting = w;
    yMin = (flags & chartFlagHasYMin) != 0 ? rawYMin : null;
    yMax = (flags & chartFlagHasYMax) != 0 ? rawYMax : null;
  }

  @override
  void onAxisLabel(int axis, int idx, String label) {
    if (failed) return;
    if (axis < 0 || axis > chartAxisYTitle || idx < 0 || idx >= maxAxisLabels) {
      failed = true;
      return;
    }
    switch (axis) {
      case chartAxisX:
        _setIndexed(xLabels, idx, label);
      case chartAxisY:
        _setIndexed(yLabels, idx, label);
      case chartAxisXTitle:
        xTitle = label;
      case chartAxisYTitle:
        yTitle = label;
      default:
        failed = true;
    }
  }

  @override
  void onSeriesMeta(int seriesIdx, int colorSlot, int flags, String name) {
    if (failed) return;
    if (seriesIdx < 0 ||
        seriesIdx >= maxChartSeries ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allSeriesFlags) != 0) {
      failed = true;
      return;
    }
    final s = _ensureSeries(seriesIdx);
    s.name = name;
    s.colorSlot = NveChartColorSlot.fromWire(colorSlot);
    s.areaFill = (flags & seriesFlagAreaFill) != 0;
    s.dashed = (flags & seriesFlagDashed) != 0;
  }

  @override
  void onDataPoint(int seriesIdx, double x, double y, String label) {
    if (failed) return;
    if (seriesIdx < 0 || seriesIdx >= maxChartSeries) {
      failed = true;
      return;
    }
    _ensureSeries(seriesIdx).points.add(NveChartDataPoint(x: x, y: y, label: label));
  }

  @override
  void onReferenceLine(int axis, double value, int colorSlot, int flags, String label) {
    if (failed) return;
    if (axis < 0 ||
        axis > chartAxisY ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allRefLineFlags) != 0) {
      failed = true;
      return;
    }
    referenceLines.add(NveChartReferenceLine(
      axis: axis,
      value: value,
      colorSlot: NveChartColorSlot.fromWire(colorSlot),
      dashed: (flags & refLineFlagDashed) != 0,
      label: label,
    ));
  }

  @override
  void onTreemapGroup(int groupIdx, int colorSlot, int flags, String label) {
    if (failed) return;
    if (groupIdx < 0 ||
        groupIdx >= maxTreemapGroups ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        flags != 0) {
      failed = true;
      return;
    }
    final g = _ensureGroup(groupIdx);
    g.label = label;
    g.colorSlot = NveChartColorSlot.fromWire(colorSlot);
  }

  @override
  void onTreemapTile(int groupIdx, double weight, int colorSlot, int flags, String label, String detail) {
    if (failed) return;
    if (groupIdx < 0 ||
        groupIdx >= maxTreemapGroups ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allTileFlags) != 0) {
      failed = true;
      return;
    }
    _ensureGroup(groupIdx).items.add(NveChartTreemapItem(
          label: label,
          detail: detail,
          weight: weight,
          colorSlot: NveChartColorSlot.fromWire(colorSlot),
          hatched: (flags & tileFlagHatched) != 0,
        ));
  }

  @override
  void onHeatmapCell(int row, int col, double value, int colorSlot, int flags, String label) {
    if (failed) return;
    if (row < 0 ||
        row >= maxHeatmapDim ||
        col < 0 ||
        col >= maxHeatmapDim ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        flags != 0) {
      failed = true;
      return;
    }
    heatmapCells.add(NveChartHeatmapCell(
      row: row,
      col: col,
      value: value,
      colorSlot: NveChartColorSlot.fromWire(colorSlot),
      label: label,
    ));
  }

  static void _setIndexed(List<String> list, int idx, String val) {
    while (list.length <= idx) {
      list.add('');
    }
    list[idx] = val;
  }

  _MutableSeries _ensureSeries(int idx) {
    while (series.length <= idx) {
      series.add(_MutableSeries(NveChartColorSlot.series(series.length)));
    }
    return series[idx];
  }

  _MutableGroup _ensureGroup(int idx) {
    while (groups.length <= idx) {
      groups.add(_MutableGroup(NveChartColorSlot.series(groups.length)));
    }
    return groups[idx];
  }

  NveChartSpecData build() => NveChartSpecData(
        contentHash: contentHash,
        kind: kind,
        horizontal: horizontal,
        showGrid: showGrid,
        showAxes: showAxes,
        showLegend: showLegend,
        yScale: yScale,
        yFormat: yFormat,
        weighting: weighting,
        yMin: yMin,
        yMax: yMax,
        xTitle: xTitle,
        yTitle: yTitle,
        xLabels: List<String>.unmodifiable(xLabels),
        yLabels: List<String>.unmodifiable(yLabels),
        series: List<NveChartSeries>.unmodifiable(<NveChartSeries>[
          for (final ms in series)
            NveChartSeries(
              name: ms.name,
              colorSlot: ms.colorSlot,
              areaFill: ms.areaFill,
              dashed: ms.dashed,
              points: List<NveChartDataPoint>.unmodifiable(ms.points),
            ),
        ]),
        referenceLines: List<NveChartReferenceLine>.unmodifiable(referenceLines),
        treemapGroups: List<NveChartTreemapGroup>.unmodifiable(<NveChartTreemapGroup>[
          for (final mg in groups)
            NveChartTreemapGroup(
              label: mg.label,
              colorSlot: mg.colorSlot,
              items: List<NveChartTreemapItem>.unmodifiable(mg.items),
            ),
        ]),
        heatmapCells: List<NveChartHeatmapCell>.unmodifiable(heatmapCells),
      );
}
