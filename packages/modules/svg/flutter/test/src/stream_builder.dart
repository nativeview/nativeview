/// Fluent `nv.res.svg_picture` flat op-stream builder for Flutter pixel tests.
library;

import 'dart:typed_data';

import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

final class SvgStreamBuilder {
  SvgStreamBuilder(this.vw, this.vh, {this.vx = 0.0, this.vy = 0.0});

  final double vx;
  final double vy;
  final double vw;
  final double vh;
  final List<int> _words = <int>[];
  int _opCount = 0;

  static int _f32(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

  void _op(int opcode, [List<int> args = const <int>[]]) {
    _opCount++;
    _words.add(opcode);
    _words.addAll(args);
  }

  SvgStreamBuilder moveTo(double x, double y) {
    _op(NvSvgPicture.opMoveTo, <int>[_f32(x), _f32(y)]);
    return this;
  }

  SvgStreamBuilder lineTo(double x, double y) {
    _op(NvSvgPicture.opLineTo, <int>[_f32(x), _f32(y)]);
    return this;
  }

  SvgStreamBuilder close() {
    _op(NvSvgPicture.opClose);
    return this;
  }

  SvgStreamBuilder rect(double x, double y, double w, double h) => this
    ..moveTo(x, y)
    ..lineTo(x + w, y)
    ..lineTo(x + w, y + h)
    ..lineTo(x, y + h)
    ..close();

  SvgStreamBuilder linearGradient({
    int slot = nvSvgGradientSlotFill,
    int spread = nvSvgSpreadPad,
    required double x1,
    required double y1,
    required double x2,
    required double y2,
    required List<(double, int)> stops,
    double a = 1.0,
    double b = 0.0,
    double c = 0.0,
    double d = 1.0,
    double e = 0.0,
    double f = 0.0,
  }) {
    _op(NvSvgPicture.opBeginLinearGradient, <int>[
      slot,
      spread,
      _f32(x1),
      _f32(y1),
      _f32(x2),
      _f32(y2),
      _f32(a),
      _f32(b),
      _f32(c),
      _f32(d),
      _f32(e),
      _f32(f),
    ]);
    for (final (off, rgba) in stops) {
      _op(NvSvgPicture.opGradientStop, <int>[_f32(off), rgba]);
    }
    return this;
  }

  SvgStreamBuilder radialGradient({
    int slot = nvSvgGradientSlotFill,
    int spread = nvSvgSpreadPad,
    required double cx,
    required double cy,
    required double r,
    double? fx,
    double? fy,
    double fr = 0.0,
    required List<(double, int)> stops,
    double a = 1.0,
    double b = 0.0,
    double c = 0.0,
    double d = 1.0,
    double e = 0.0,
    double f = 0.0,
  }) {
    _op(NvSvgPicture.opBeginRadialGradient, <int>[
      slot,
      spread,
      _f32(cx),
      _f32(cy),
      _f32(r),
      _f32(fx ?? cx),
      _f32(fy ?? cy),
      _f32(fr),
      _f32(a),
      _f32(b),
      _f32(c),
      _f32(d),
      _f32(e),
      _f32(f),
    ]);
    for (final (off, rgba) in stops) {
      _op(NvSvgPicture.opGradientStop, <int>[_f32(off), rgba]);
    }
    return this;
  }

  SvgStreamBuilder dash(List<(double, double)> pairs, {double offset = 0.0}) {
    for (final (on, off) in pairs) {
      _op(NvSvgPicture.opStrokeDashPair, <int>[_f32(on), _f32(off)]);
    }
    if (offset != 0.0) {
      _op(NvSvgPicture.opStrokeDashOffset, <int>[_f32(offset)]);
    }
    return this;
  }

  SvgStreamBuilder paintPath({
    required int flags,
    int fill = 0,
    int stroke = 0,
    double strokeWidth = 0.0,
  }) {
    _op(NvSvgPicture.opPaintPath, <int>[flags, fill, stroke, _f32(strokeWidth)]);
    return this;
  }

  SvgStreamBuilder pushClip({bool evenOdd = false}) {
    _op(NvSvgPicture.opPushClip, <int>[evenOdd ? 1 : 0]);
    return this;
  }

  SvgStreamBuilder popClip() {
    _op(NvSvgPicture.opPopClip);
    return this;
  }

  SvgStreamBuilder pushLayer({
    double opacity = 1.0,
    double blurSigma = 0.0,
    double shadowDx = 0.0,
    double shadowDy = 0.0,
    double shadowSigma = 0.0,
    int shadowColor = 0,
  }) {
    _op(NvSvgPicture.opPushLayer, <int>[
      _f32(opacity),
      _f32(blurSigma),
      _f32(shadowDx),
      _f32(shadowDy),
      _f32(shadowSigma),
      shadowColor,
    ]);
    return this;
  }

  SvgStreamBuilder popLayer() {
    _op(NvSvgPicture.opPopLayer);
    return this;
  }

  Uint8List build() {
    final all = <int>[
      _opCount,
      0,
      0,
      _f32(vx),
      _f32(vy),
      _f32(vw),
      _f32(vh),
      ..._words,
    ];
    final out = Uint8List(all.length * 4);
    final bd = ByteData.sublistView(out);
    for (var i = 0; i < all.length; i++) {
      bd.setUint32(i * 4, all[i], Endian.little);
    }
    return out;
  }
}
