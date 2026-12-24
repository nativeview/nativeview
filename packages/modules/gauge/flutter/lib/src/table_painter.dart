/// Thin Scene Adapter [NvTablePainter] for `nv.gauge` ([GaugeTable]) delegating all drawing
/// to [GaugeCanvasPainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_gauge_dart/nativeview_gauge_dart.dart';

import 'canvas_painter.dart';

/// `nv.gauge` (`packages/modules/gauge`): decodes [GaugeRow] from `TableReader` and delegates
/// painting to [GaugeCanvasPainter].
final class NvGaugeTablePainter extends NvTablePainter {
  NvGaugeTablePainter([GaugeCanvasPainter? painter]) : _painter = painter ?? GaugeCanvasPainter();

  final GaugeCanvasPainter _painter;

  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @override
  Key64 get tableKey => GaugeTable.key;

  TableReader? _typographyTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    }
    return _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final s = ctx.tree.s;
    final decoded = GaugeRow.decode(table, row);
    final frac = normalizeGaugeFraction(decoded.value, decoded.min, decoded.max);
    final inherited = nvInheritedTextColor(s, _typographyTable(s), index);
    final fg = decoded.tint ?? Rgba(inherited);
    final valueText = s.str(table, row, GaugeTable.valueText);

    _painter.paint(
      canvas: ctx.canvas,
      rect: rect,
      fraction: frac,
      circular: isCircularGaugeStyle(decoded.style),
      foregroundColor: nvColor(fg.packed),
      textColor: nvColor(inherited),
      valueText: valueText,
      borderRadius: radius,
    );
  }
}
