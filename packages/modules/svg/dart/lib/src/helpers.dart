/// Pure-Dart helpers for `nv.svg` (`nv.res.svg_picture`) matching `packages/modules/svg/src/`.
library;

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'nv_svg_picture.generated.dart';
import 'nv_svg_tables.generated.dart';

/// Resource kind of `nv.svg` pictures (`nv.res.svg_picture`), single-sourced from [SvgTable].
const Key64 svgPictureResourceKind = SvgTable.pictureResourceKind;

/// Fixed upper bounds and discriminants matching `packages/modules/svg/src/desc.rs`.
const int nvSvgMaxGradientStops = 64;
const int nvSvgMaxDashPairs = 16;
const int nvSvgMaxScopeDepth = 32;
const double nvSvgMaxFilterSigma = 256.0;
const int nvSvgGradientSlotFill = 0;
const int nvSvgGradientSlotStroke = 1;
const int nvSvgSpreadPad = 0;
const int nvSvgSpreadReflect = 1;
const int nvSvgSpreadRepeat = 2;

/// `PaintPath.flags` bits single-sourced from [NvSvgPicture].
const int nvSvgPaintFill = NvSvgPicture.paintFill;
const int nvSvgPaintStroke = NvSvgPicture.paintStroke;
const int nvSvgPaintEvenOdd = NvSvgPicture.paintEvenOdd;
const int nvSvgPaintFillCurrentColor = NvSvgPicture.paintFillCurrentColor;
const int nvSvgPaintStrokeCurrentColor = NvSvgPicture.paintStrokeCurrentColor;
const int nvSvgPaintStrokeCapButt = NvSvgPicture.paintStrokeCapButt;
const int nvSvgPaintStrokeCapSquare = NvSvgPicture.paintStrokeCapSquare;
const int nvSvgPaintStrokeJoinMiter = NvSvgPicture.paintStrokeJoinMiter;
const int nvSvgPaintStrokeJoinBevel = NvSvgPicture.paintStrokeJoinBevel;
const int nvSvgPaintFillGradient = NvSvgPicture.paintFillGradient;
const int nvSvgPaintStrokeGradient = NvSvgPicture.paintStrokeGradient;
const int nvSvgPaintCurrentColorMask = nvSvgPaintFillCurrentColor | nvSvgPaintStrokeCurrentColor;

/// `nativeview_svg::Paint::resolve` delegated to generated [NvSvgPicture.resolveTintedColor].
int nvSvgResolvePaint(int untinted, {required bool currentColor, int? tint}) =>
    NvSvgPicture.resolveTintedColor(untinted, tinted: currentColor, tint: tint);

/// `nativeview_svg::view_box_transform`: `(scale, dx, dy)` mapping the `viewBox` (from a validated header:
/// finite, with a positive extent) into `(0, 0, w, h)` (uniform `xMidYMid meet`); `null` when
/// nothing can be drawn.
(double, double, double)? nvSvgViewBoxTransform(double vx, double vy, double vw, double vh, double w, double h) {
  if (!w.isFinite || !h.isFinite || w <= 0 || h <= 0 || vw <= 1e-6 || vh <= 1e-6) return null;
  final scale = (w / vw) < (h / vh) ? w / vw : h / vh;
  if (!scale.isFinite || scale <= 0) return null;
  return (scale, (w - vw * scale) * 0.5 - vx * scale, (h - vh * scale) * 0.5 - vy * scale);
}
