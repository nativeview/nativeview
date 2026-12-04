/// Opt-in [NvTablePainter] for `nv.svg` ([SvgTable]) painting `nv.res.svg_picture` payloads
/// via [NvSvgPicturePainter] inside `packages/backends/flutter`'s [NvScenePainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

import 'svg_picture_painter.dart';

/// `nv.svg` (`packages/modules/svg`): `picture: Res<SvgPicture>` (`nv.res.svg_picture`) and
/// `tint: Option<Rgba>`, driven by the generated [SvgTable] mirror and painted through `dart:ui`
/// paths by [NvSvgPicturePainter].
final class NvSvgTablePainter extends NvTablePainter {
  NvSvgTablePainter([NvSvgPicturePainter? painter]) : _painter = painter ?? NvSvgPicturePainter();

  static const Key64 key = SvgTable.key;
  static final FieldSpec picture = SvgTable.picture;
  static final FieldSpec tint = SvgTable.tint;

  final NvSvgPicturePainter _painter;

  @override
  Key64 get tableKey => SvgTable.key;

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, SvgTable.picture), expectedKind: SvgTable.pictureResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, tint: table.optColor(row, SvgTable.tint)?.packed, borderRadius: radius);
    }
  }
}
