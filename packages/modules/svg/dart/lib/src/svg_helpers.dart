/// Pure-Dart helpers for `nve.svg` (`nve.res.svg_picture`) matching `packages/modules/svg/src/`.
library;

import 'package:nve_host/nve_host.dart' show Key64;

import 'nve_svg_tables.generated.dart';

/// Resource kind of `nve.svg` pictures (`nve.res.svg_picture`), single-sourced from [SvgTable].
const Key64 svgPictureResourceKind = SvgTable.pictureResourceKind;

/// `PaintPath.flags` bits (`nve_svg::PAINT_*`).
const int nveSvgPaintFill = 1;
const int nveSvgPaintStroke = 1 << 1;
const int nveSvgPaintEvenOdd = 1 << 2;
const int nveSvgPaintFillCurrentColor = 1 << 3;
const int nveSvgPaintStrokeCurrentColor = 1 << 4;

/// `nve_svg::Paint::resolve` on packed RGBA: a `currentColor` paint ([untinted] is black at its
/// opacity) takes `tint.rgb` at `(tint.a * opacity + 127) / 255`; fixed colors never change.
int nveSvgResolvePaint(int untinted, {required bool currentColor, int? tint}) {
  if (!currentColor || tint == null) return untinted;
  final alpha = (((tint >>> 24) & 0xFF) * ((untinted >>> 24) & 0xFF) + 127) ~/ 255;
  return (tint & 0x00FFFFFF) | (alpha << 24);
}

/// `nve_svg::view_box_transform`: `(scale, dx, dy)` mapping the `viewBox` (from a validated header:
/// finite, with a positive extent) into `(0, 0, w, h)` (uniform `xMidYMid meet`); `null` when
/// nothing can be drawn.
(double, double, double)? nveSvgViewBoxTransform(double vx, double vy, double vw, double vh, double w, double h) {
  if (!w.isFinite || !h.isFinite || w <= 0 || h <= 0 || vw <= 1e-6 || vh <= 1e-6) return null;
  final scale = (w / vw) < (h / vh) ? w / vw : h / vh;
  if (!scale.isFinite || scale <= 0) return null;
  return (scale, (w - vw * scale) * 0.5 - vx * scale, (h - vh * scale) * 0.5 - vy * scale);
}
