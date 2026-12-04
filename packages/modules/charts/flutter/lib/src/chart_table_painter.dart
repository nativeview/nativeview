/// Opt-in [NveTablePainter] for `nve.chart` ([ChartTable]) decoding `nve.res.chart_spec` and
/// `nve.res.chart_palette` resources and painting them via [NveChartPainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nve_charts_dart/nve_charts_dart.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'chart_painter.dart';

/// `nve.chart` (`packages/modules/charts`): reads `spec: Res<ChartSpec>` and optional
/// `palette: Res<ChartPalette>` using generated [ChartTable] specs and renders through [NveChartPainter].
final class NveChartTablePainter implements NveTablePainter {
  NveChartTablePainter([NveChartPainter? painter]) : _painter = painter ?? NveChartPainter();

  final NveChartPainter _painter;

  @override
  Key64 get tableKey => ChartTable.key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final resources = ctx.resources;
    if (resources == null) {
      return;
    }
    final specBytes = resources.payload(
      table.resource(row, ChartTable.spec),
      expectedKind: ChartTable.specResourceKind,
    );
    if (specBytes == null || specBytes.isEmpty) {
      return;
    }
    final spec = NveChartSpecData.decode(specBytes);
    if (spec == null) {
      return;
    }
    final palId = table.resource(row, ChartTable.palette);
    final palBytes = palId == 0
        ? null
        : resources.payload(palId, expectedKind: ChartTable.paletteResourceKind);
    final palette = (palBytes != null ? NveChartPalette.decode(palBytes) : null) ??
        NveChartPalette.defaultDark;
    _painter.paint(ctx.canvas, rect, spec, palette, borderRadius: radius);
  }
}
