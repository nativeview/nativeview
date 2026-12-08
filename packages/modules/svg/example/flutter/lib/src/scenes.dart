/// Encodes every interactive SVG showcase scene into a validated flat `nv.res.svg_picture`
/// word buffer for [NvSvgTablePainter] and [NvSvgPicturePainter].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'picture_encoder.dart';
import 'state.dart';

const double _baseViewBoxW = 320.0;
const double _baseViewBoxH = 140.0;

(double, double, double, double) _zoomedViewBox(double zoomScale) {
  final scale = zoomScale.clamp(0.5, 2.0).toDouble();
  final vw = _baseViewBoxW / scale;
  final vh = _baseViewBoxH / scale;
  return ((_baseViewBoxW - vw) * 0.5, (_baseViewBoxH - vh) * 0.5, vw, vh);
}

/// Encodes the active [ShowcaseScene] for [config].
(Uint8List, PictureMetrics) encodeShowcasePicture(SvgShowcaseConfig config) {
  final (vx, vy, vw, vh) = _zoomedViewBox(config.zoom.scale);
  final enc = SvgPictureEncoder(
    viewBoxX: vx,
    viewBoxY: vy,
    viewBoxWidth: vw,
    viewBoxHeight: vh,
    contentHashLo: config.scene.index + 1,
    contentHashHi: config.zoom.percent,
  );
  switch (config.scene) {
    case ShowcaseScene.iconsTint:
      _emitIconsTint(enc);
    case ShowcaseScene.bezierFillRules:
      _emitBezierFillRules(enc);
    case ShowcaseScene.transformsClip:
      _emitTransformsClip(enc);
    case ShowcaseScene.rtlMirroring:
      _emitRtlMirroring(enc);
  }
  return enc.finish();
}

void _emitIconsTint(SvgPictureEncoder p) {
  final fixedGold = packRgba(250, 204, 21);
  final fixedCoral = packRgba(244, 63, 94);
  final fixedSlate = packRgba(148, 163, 184);
  final darkStroke = packRgba(15, 23, 42);
  final ccFull = packRgba(0, 0, 0, 255);
  final ccWash = packRgba(0, 0, 0, 110);
  final ccMid = packRgba(0, 0, 0, 185);

  p
    ..moveTo(56, 20)
    ..lineTo(92, 32)
    ..lineTo(92, 66)
    ..cubicTo(92, 94, 74, 110, 56, 118)
    ..cubicTo(38, 110, 20, 94, 20, 66)
    ..lineTo(20, 32)
    ..close()
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor,
      fillRgba: ccWash,
      strokeRgba: ccFull,
      strokeWidth: 3.0,
    )
    ..moveTo(38, 66)
    ..lineTo(51, 80)
    ..lineTo(76, 50)
    ..paintPath(
      flags: nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor,
      strokeRgba: ccFull,
      strokeWidth: 5.5,
    )
    ..addStar(86, 26, 11.0, 4.8, 5)
    ..paintPath(flags: nvSvgPaintFill, fillRgba: fixedGold);

  const k = 0.55228475 * 26.0;
  p
    ..moveTo(160, 24)
    ..cubicTo(160 + k, 24, 186, 50 - k, 186, 50)
    ..lineTo(186, 78)
    ..lineTo(196, 92)
    ..lineTo(124, 92)
    ..lineTo(134, 78)
    ..lineTo(134, 50)
    ..cubicTo(134, 50 - k, 160 - k, 24, 160, 24)
    ..close()
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor,
      fillRgba: ccFull,
      strokeRgba: ccMid,
      strokeWidth: 2.0,
    )
    ..moveTo(148, 98)
    ..cubicTo(148, 108, 172, 108, 172, 98)
    ..close()
    ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor, fillRgba: ccMid)
    ..addCircle(186, 34, 9.0)
    ..paintPath(flags: nvSvgPaintFill, fillRgba: fixedCoral);

  const tracks = <(double, double)>[(38.0, 244.0), (70.0, 276.0), (102.0, 256.0)];
  for (var idx = 0; idx < tracks.length; idx++) {
    final (y, knobX) = tracks[idx];
    p
      ..moveTo(224, y)
      ..lineTo(298, y)
      ..paintPath(flags: nvSvgPaintStroke, strokeRgba: fixedSlate, strokeWidth: 4.0)
      ..addCircle(knobX, y, 8.5);
    if (idx == 1) {
      p.paintPath(
        flags: nvSvgPaintFill | nvSvgPaintStroke,
        fillRgba: fixedGold,
        strokeRgba: darkStroke,
        strokeWidth: 2.0,
      );
    } else {
      p.paintPath(
        flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintStroke,
        fillRgba: ccFull,
        strokeRgba: darkStroke,
        strokeWidth: 2.0,
      );
    }
  }
}

void _emitBezierFillRules(SvgPictureEncoder p) {
  final fixedAmber = packRgba(251, 191, 36);
  final fixedRose = packRgba(244, 63, 94);
  final fixedIndigo = packRgba(129, 140, 248);
  final ccFull = packRgba(0, 0, 0, 255);
  final ccMid = packRgba(0, 0, 0, 175);

  p
    ..addCircle(58, 70, 38.0)
    ..addCircle(58, 70, 19.0)
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintEvenOdd | nvSvgPaintStroke,
      fillRgba: ccFull,
      strokeRgba: fixedAmber,
      strokeWidth: 2.5,
    )
    ..addCircle(152, 70, 36.0)
    ..addCircle(152, 70, 18.0)
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintStroke,
      fillRgba: ccMid,
      strokeRgba: fixedIndigo,
      strokeWidth: 2.5,
    )
    ..addStar(152, 70, 24.0, 10.0, 6)
    ..paintPath(flags: nvSvgPaintFill | nvSvgPaintEvenOdd, fillRgba: fixedAmber)
    ..moveTo(212, 42)
    ..cubicTo(234, 8, 268, 76, 298, 34)
    ..paintPath(
      flags: nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor,
      strokeRgba: ccFull,
      strokeWidth: 6.0,
    )
    ..moveTo(212, 72)
    ..quadTo(255, 34, 298, 72)
    ..paintPath(
      flags: nvSvgPaintStroke | nvSvgPaintStrokeCapButt | nvSvgPaintStrokeJoinMiter,
      strokeRgba: fixedRose,
      strokeWidth: 5.5,
    )
    ..moveTo(214, 114)
    ..lineTo(238, 92)
    ..lineTo(260, 116)
    ..lineTo(286, 92)
    ..lineTo(302, 110)
    ..paintPath(
      flags: nvSvgPaintStroke | nvSvgPaintStrokeCapSquare | nvSvgPaintStrokeJoinBevel,
      strokeRgba: fixedAmber,
      strokeWidth: 5.0,
    );
}

void _emitTransformsClip(SvgPictureEncoder p) {
  final fixedCyan = packRgba(34, 211, 238);
  final fixedViolet = packRgba(167, 139, 250);
  final maskBg = packRgba(15, 23, 42, 225);
  final darkStroke = packRgba(15, 23, 42);
  final ccFull = packRgba(0, 0, 0, 255);
  final ccLight = packRgba(0, 0, 0, 95);
  final ccSoft = packRgba(0, 0, 0, 165);

  for (var idx = 0; idx < 7; idx++) {
    final offset = idx * 44.0 - 20.0;
    p
      ..moveTo(offset, 130)
      ..lineTo(offset + 110, 10)
      ..paintPath(
        flags: nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor | nvSvgPaintStrokeCapButt,
        strokeRgba: ccLight,
        strokeWidth: 3.0,
      );
  }

  const cx = 160.0;
  const cy = 70.0;
  final diamonds = <(double, double, double, bool, int)>[
    (0.0, 58.0, 22.0, true, ccFull),
    (math.pi * 0.25, 54.0, 18.0, false, fixedViolet),
    (math.pi * 0.5, 58.0, 22.0, false, fixedCyan),
    (math.pi * 0.75, 54.0, 18.0, true, ccSoft),
  ];
  for (final (angle, rx, ry, isCc, fill) in diamonds) {
    final s = math.sin(angle);
    final c = math.cos(angle);
    final raw = <(double, double)>[(rx, 0), (0, ry), (-rx, 0), (0, -ry)];
    final rotated = <(double, double)>[
      for (final (px, py) in raw) (cx + px * c - py * s, cy + px * s + py * c),
    ];
    p
      ..addPolygon(rotated)
      ..paintPath(
        flags: nvSvgPaintFill |
            (isCc ? nvSvgPaintFillCurrentColor : 0) |
            nvSvgPaintStroke |
            nvSvgPaintStrokeJoinMiter,
        fillRgba: fill,
        strokeRgba: darkStroke,
        strokeWidth: 1.5,
      );
  }

  p
    ..addRect(12, 10, 296, 120)
    ..addCircle(cx, cy, 52.0)
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintEvenOdd | nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor,
      fillRgba: maskBg,
      strokeRgba: ccFull,
      strokeWidth: 2.5,
    )
    ..addCircle(cx, cy, 10.0)
    ..paintPath(flags: nvSvgPaintFill, fillRgba: packRgba(250, 204, 21));
}

void _emitRtlMirroring(SvgPictureEncoder p) {
  final fixedAmber = packRgba(250, 204, 21);
  final fixedSlate = packRgba(148, 163, 184, 110);
  final ccFull = packRgba(0, 0, 0, 255);
  final ccMid = packRgba(0, 0, 0, 185);

  p
    ..addPolygon(const <(double, double)>[
      (22, 44),
      (84, 44),
      (84, 22),
      (134, 70),
      (84, 118),
      (84, 96),
      (22, 96),
    ])
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor | nvSvgPaintStroke,
      fillRgba: ccFull,
      strokeRgba: fixedAmber,
      strokeWidth: 3.0,
    )
    ..addRect(24, 16, 56, 12)
    ..paintPath(flags: nvSvgPaintFill, fillRgba: fixedAmber)
    ..addRect(24, 112, 44, 12)
    ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor, fillRgba: ccMid)
    ..addCircle(284, 70, 7.0)
    ..paintPath(flags: nvSvgPaintStroke, strokeRgba: fixedSlate, strokeWidth: 2.0);
}
