/// Opt-in [NveTablePainter] for `nve.svg` ([SvgTable]) painting `nve.res.svg_picture` payloads
/// via [NveSvgPicturePainter] inside `packages/backends/flutter`'s [NveScenePainter].
library;

import 'package:flutter/rendering.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_svg_dart/nve_svg_dart.dart';

import 'svg_picture_painter.dart';

/// `nve.svg` (`packages/modules/svg`): `picture: Res<SvgPicture>` (`nve.res.svg_picture`) and
/// `tint: Option<Rgba>`, driven by the generated [SvgTable] mirror and painted through `dart:ui`
/// paths by [NveSvgPicturePainter].
final class NveSvgTablePainter implements NveTablePainter {
  NveSvgTablePainter([NveSvgPicturePainter? painter]) : _painter = painter ?? NveSvgPicturePainter();

  static const Key64 key = SvgTable.key;
  static final FieldSpec picture = SvgTable.picture;
  static final FieldSpec tint = SvgTable.tint;

  final NveSvgPicturePainter _painter;

  @override
  Key64 get tableKey => SvgTable.key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, SvgTable.picture), expectedKind: SvgTable.pictureResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, tint: table.optColor(row, SvgTable.tint)?.packed, borderRadius: radius);
    }
  }
}
