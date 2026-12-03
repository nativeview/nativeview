/// Opt-in [NveTablePainter] for `nve.canvas` ([CanvasTable]) painting flat `nve.res.draw_list`
/// payloads via [NveDrawListPainter] inside `packages/backends/flutter`'s [NveScenePainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nve_canvas_dart/nve_canvas_dart.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'draw_list_painter.dart';

/// `nve.canvas` (`packages/modules/canvas`): `draw_list: Res<DrawList>` (flat `nve.res.draw_list`
/// `u32`-word payload), driven by the generated [CanvasTable] mirror.
final class NveCanvasTablePainter implements NveTablePainter {
  NveCanvasTablePainter([NveDrawListPainter? painter]) : _painter = painter ?? NveDrawListPainter();

  static const Key64 key = CanvasTable.key;
  static final FieldSpec drawList = CanvasTable.drawList;

  final NveDrawListPainter _painter;

  @override
  Key64 get tableKey => CanvasTable.key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, CanvasTable.drawList), expectedKind: CanvasTable.drawListResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, borderRadius: radius);
    }
  }
}
