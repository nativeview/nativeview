/// Opt-in [NvTablePainter] for `nv.svg` ([SvgTable]) painting `nv.res.svg_picture` payloads
/// via [NvSvgPicturePainter] inside `packages/backends/flutter`'s [NvScenePainter].
library;

import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

import 'picture_painter.dart';

/// `nv.svg` (`packages/modules/svg`): `picture: Res<SvgPicture>` (`nv.res.svg_picture`) and
/// `tint: Option<Rgba>`, driven by the generated [SvgTable] mirror and painted through `dart:ui`
/// paths by [NvSvgPicturePainter].
///
/// Untinted `currentColor` paints resolve against the node's inherited text color
/// (`nv.typography.color`), while tint-invariant pictures skip typography lookup and pass a `null`
/// tint.
final class NvSvgTablePainter extends NvTablePainter {
  NvSvgTablePainter([NvSvgPicturePainter? painter]) : _painter = painter ?? NvSvgPicturePainter();

  static const Key64 key = SvgTable.key;
  static final FieldSpec picture = SvgTable.picture;
  static final FieldSpec tint = SvgTable.tint;

  final NvSvgPicturePainter _painter;
  final Expando<bool> _hasCurrentColorCache = Expando<bool>('nv_svg_has_current_color');
  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotResolved = false;
  int _typoSlot = -1;

  @override
  Key64 get tableKey => SvgTable.key;

  TableReader? _typographyTable(SceneReader s) {
    if (!_slotResolved || _resolvedEpoch != s.sceneEpoch || _resolvedLayoutHash != s.tableLayoutHash) {
      _resolvedEpoch = s.sceneEpoch;
      _resolvedLayoutHash = s.tableLayoutHash;
      _slotResolved = true;
      _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    }
    return _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
  }

  bool _hasCurrentColor(Uint8List bytes) {
    final cached = _hasCurrentColorCache[bytes];
    if (cached != null) return cached;
    final (err, seenFlags) = NvSvgPicture.validateWithFlags(bytes);
    final has = err == null && (seenFlags & (nvSvgPaintFillCurrentColor | nvSvgPaintStrokeCurrentColor)) != 0;
    _hasCurrentColorCache[bytes] = has;
    return has;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, SvgTable.picture), expectedKind: SvgTable.pictureResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      final int? effectiveTint;
      if (_hasCurrentColor(bytes)) {
        effectiveTint = table.optColor(row, SvgTable.tint)?.packed ??
            nvInheritedTextColor(ctx.tree.s, _typographyTable(ctx.tree.s), index);
      } else {
        effectiveTint = null;
      }
      _painter.paint(ctx.canvas, rect, bytes, tint: effectiveTint, borderRadius: radius);
    }
  }
}
