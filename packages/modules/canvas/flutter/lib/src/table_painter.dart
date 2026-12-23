/// Opt-in [NvTablePainter] for `nv.canvas` ([CanvasTable]) painting flat `nv.res.draw_list`
/// payloads via [NvDrawListPainter] inside `packages/backends/flutter`'s [NvScenePainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nativeview_canvas_dart/nativeview_canvas_dart.dart';
import 'package:nativeview_flutter/web.dart';

import 'draw_list_painter.dart';

/// `nv.canvas` (`packages/modules/canvas`): `draw_list: Res<DrawList>` (flat `nv.res.draw_list`
/// `u32`-word payload), driven by the generated [CanvasTable] mirror.
final class NvCanvasTablePainter extends NvTablePainter {
  NvCanvasTablePainter([NvDrawListPainter? painter]) : _painter = painter ?? NvDrawListPainter();

  static const Key64 key = CanvasTable.key;
  static final FieldSpec drawList = CanvasTable.drawList;

  final NvDrawListPainter _painter;

  @override
  Key64 get tableKey => CanvasTable.key;

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final decoded = CanvasRow.decode(table, row);
    final bytes = ctx.resources?.payload(decoded.drawList, expectedKind: CanvasTable.drawListResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, borderRadius: radius);
    }
  }
}
