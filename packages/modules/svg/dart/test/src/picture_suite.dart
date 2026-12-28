import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class SvgCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');
}

Uint8List _words(List<int> words) {
  final Uint8List out = Uint8List(words.length * 4);
  final ByteData view = ByteData.sublistView(out);
  for (int i = 0; i < words.length; i++) {
    view.setUint32(i * 4, words[i], Endian.little);
  }
  return out;
}

int _f32(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

final class _SvgLogSink implements NvSvgPictureSink {
  final List<String> events = <String>[];

  @override
  void onHeader(int hashLo, int hashHi, double vx, double vy, double vw, double vh) =>
      events.add('hdr:$hashLo,$hashHi,$vx,$vy,$vw,$vh');

  @override
  void onMoveTo(double x, double y) => events.add('M:$x,$y');

  @override
  void onLineTo(double x, double y) => events.add('L:$x,$y');

  @override
  void onQuadTo(double cx, double cy, double x, double y) => events.add('Q:$cx,$cy,$x,$y');

  @override
  void onCubicTo(double c1x, double c1y, double c2x, double c2y, double x, double y) =>
      events.add('C:$c1x,$c1y,$c2x,$c2y,$x,$y');

  @override
  void onClose() => events.add('Z');

  @override
  void onPaintPath(int flags, int fillRgba, int strokeRgba, double strokeWidth) =>
      events.add('P:$flags,$fillRgba,$strokeRgba,$strokeWidth');

  static String _f(double v) => v.toStringAsFixed(1);

  @override
  void onBeginLinearGradient(int slot, int spread, double x1, double y1, double x2, double y2,
      double a, double b, double c, double d, double e, double f) =>
      events.add('LG:$slot,$spread,${_f(x1)},${_f(y1)},${_f(x2)},${_f(y2)},${_f(a)},${_f(b)},${_f(c)},${_f(d)},${_f(e)},${_f(f)}');

  @override
  void onBeginRadialGradient(int slot, int spread, double cx, double cy, double r,
      double fx, double fy, double fr,
      double a, double b, double c, double d, double e, double f) =>
      events.add('RG:$slot,$spread,${_f(cx)},${_f(cy)},${_f(r)},${_f(fx)},${_f(fy)},${_f(fr)},${_f(a)},${_f(b)},${_f(c)},${_f(d)},${_f(e)},${_f(f)}');

  @override
  void onGradientStop(double offset, int color) => events.add('GS:${_f(offset)},$color');

  @override
  void onStrokeDashPair(double on, double off) => events.add('SD:${_f(on)},${_f(off)}');

  @override
  void onStrokeDashOffset(double offset) => events.add('SO:${_f(offset)}');

  @override
  void onPushClip(int evenOdd) => events.add('PC:$evenOdd');

  @override
  void onPopClip() => events.add('XC');

  @override
  void onSetLayerMorphology(int morphOp, double rx, double ry, double shadowSpread) =>
      events.add('LM:$morphOp,${_f(rx)},${_f(ry)},${_f(shadowSpread)}');

  @override
  void onPushLayer(double opacity, double blurSigma, double shadowDx, double shadowDy,
      double shadowSigma, int shadowColor) =>
      events.add('PL:${_f(opacity)},${_f(blurSigma)},${_f(shadowDx)},${_f(shadowDy)},${_f(shadowSigma)},$shadowColor');

  @override
  void onPopLayer() => events.add('XL');
}

Uint8List _sampleSvgPicture() => _words(<int>[
      6, // opCount
      0x11223344, 0x55667788, // contentHashLo, contentHashHi
      _f32(0.0), _f32(0.0), _f32(24.0), _f32(24.0), // viewBox
      NvSvgPicture.opMoveTo, _f32(1.0), _f32(2.0),
      NvSvgPicture.opLineTo, _f32(10.0), _f32(2.0),
      NvSvgPicture.opQuadTo, _f32(12.0), _f32(6.0), _f32(10.0), _f32(10.0),
      NvSvgPicture.opCubicTo, _f32(8.0), _f32(12.0), _f32(4.0), _f32(12.0), _f32(1.0), _f32(10.0),
      NvSvgPicture.opClose,
      NvSvgPicture.opPaintPath, nvSvgPaintFill | nvSvgPaintStroke, 0xFF0000FF, 0xFF00FF00, _f32(2.0),
    ]);

/// `SvgTable`, `NvSvgPicture` flat-op validation/decoding, and helper parity (VM + JS).
void runSvgPictureSuite(SvgCheck c, {List<(int, int, int)>? roundingVectors}) {
  c.eq(NvSvgTables.all.length, 1, 'NvSvgTables.all length');
  c.eq(nvSvgTables.single.name, 'nv.svg', 'svg table name');
  c.eq(SvgTable.key, Key64.of('nv.svg'), 'SvgTable.key');
  c.eq(SvgTable.pictureResourceKind, NvSvgPicture.kind, 'SvgTable.pictureResourceKind');
  c.eq(svgPictureResourceKind, NvSvgPicture.kind, 'svgPictureResourceKind');
  for (final f in nvSvgTables.single.fields) {
    c.that(f.fits(SvgTable.words), 'svg field fits');
  }

  final tableWords = ByteData(SvgTable.words * 4);
  for (var i = 0; i < SvgTable.words; i++) {
    tableWords.setUint32(i * 4, SvgTable.defaults[i], Endian.little);
  }
  tableWords
    ..setUint32(SvgTable.picture.word * 4, 7, Endian.little)
    ..setUint32(SvgTable.tint.word * 4, 1 << SvgTable.tint.shift, Endian.little)
    ..setUint32(SvgTable.tint.valWord * 4, 0xFF112233, Endian.little);
  final reader = TableReader(key: SvgTable.key, slot: 0, words: SvgTable.words, rowCount: 1, rows: tableWords);
  c.eq(reader.resource(0, SvgTable.picture), 7, 'SvgTable.picture read');
  c.eq(reader.optColor(0, SvgTable.tint)?.packed, 0xFF112233, 'SvgTable.tint read');

  // NvSvgPicture round-trip from offset subview.
  final pic = _sampleSvgPicture();
  final padded = Uint8List(pic.length + 5)..setRange(3, 3 + pic.length, pic);
  final sliced = Uint8List.sublistView(padded, 3, 3 + pic.length);
  final sink = _SvgLogSink();
  c.eq(NvSvgPicture.decode(sliced, sink), null, 'sample svg decodes from offset subview');
  c.eq(NvSvgPicture.opCount(sliced), 6, 'opCount');
  c.eq(sink.events.length, 7, 'header + 6 ops');
  c.that(sink.events[0].startsWith('hdr:${0x11223344},${0x55667788},'), 'header hash');
  c.eq(sink.events[5], 'Z', 'close op');

  // Truncation, trailing bytes, unknown opcode, non-positive viewBox, negative stroke width.
  for (int cut = 0; cut < pic.length; cut++) {
    c.eq(NvSvgPicture.validate(Uint8List.sublistView(pic, 0, cut)), NvSvgPictureError.truncated, 'cut $cut');
  }
  final trailing = Uint8List(pic.length + 4)..setRange(0, pic.length, pic);
  c.eq(NvSvgPicture.validate(trailing), NvSvgPictureError.trailingBytes, 'trailing bytes');
  final zeroW = Uint8List.fromList(pic)..setRange(20, 24, [0, 0, 0, 0]);
  c.eq(NvSvgPicture.validate(zeroW), NvSvgPictureError.nonPositiveFloat, 'zero viewBox width');
  final negZeroH = Uint8List.fromList(pic)..setRange(24, 28, [0, 0, 0, 0x80]);
  c.eq(NvSvgPicture.validate(negZeroH), NvSvgPictureError.nonPositiveFloat, '-0.0 viewBox height');
  final badOp = Uint8List.fromList(pic)..[28] = 99;
  c.eq(NvSvgPicture.validate(badOp), NvSvgPictureError.unknownOpcode, 'unknown opcode');
  final negStroke = _words(<int>[
    1, 0, 0, _f32(0), _f32(0), _f32(10), _f32(10),
    NvSvgPicture.opPaintPath, nvSvgPaintStroke, 0, 0xFF000000, _f32(-1.0),
  ]);
  c.eq(NvSvgPicture.validate(negStroke), NvSvgPictureError.negativeFloat, 'negative strokeWidth');

  // Strict generated paint-flag validation + seenFlags tracking.
  final (validErr, seenFlags) = NvSvgPicture.validateWithFlags(pic);
  c.eq(validErr, null, 'valid picture flags');
  c.eq(seenFlags, nvSvgPaintFill | nvSvgPaintStroke, 'seenFlags captures paint flags');
  for (final (label, flags, fill, stroke) in [
    ('unknown flag bit', 1 << 11, 0, 0),
    ('fill currentColor without fill', nvSvgPaintFillCurrentColor, 0, 0),
    ('stroke currentColor without stroke', nvSvgPaintStrokeCurrentColor, 0, 0),
    ('stroke cap butt without stroke', nvSvgPaintStrokeCapButt, 0, 0),
    ('stroke join miter without stroke', nvSvgPaintStrokeJoinMiter, 0, 0),
    ('fill gradient without fill', nvSvgPaintFillGradient, 0, 0),
    ('stroke gradient without stroke', nvSvgPaintStrokeGradient, 0, 0),
    ('absent fill non-zero word', 0, 0xFF0000FF, 0),
    ('absent stroke non-zero word', 0, 0, 0xFF0000FF),
    ('fill currentColor non-zero rgb', nvSvgPaintFill | nvSvgPaintFillCurrentColor, 0xFF000001, 0),
    ('stroke currentColor non-zero rgb', nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor, 0, 0xFF010000),
    ('fill gradient non-zero fill word', nvSvgPaintFill | nvSvgPaintFillGradient, 0xFF0000FF, 0),
    ('stroke gradient non-zero stroke word', nvSvgPaintStroke | nvSvgPaintStrokeGradient, 0, 0xFF0000FF),
  ]) {
    final bad = _words(<int>[
      1, 0, 0, _f32(0), _f32(0), _f32(10), _f32(10),
      NvSvgPicture.opPaintPath, flags, fill, stroke, _f32(1.0),
    ]);
    c.eq(NvSvgPicture.validate(bad), NvSvgPictureError.invalidFlags, label);
  }

  // Illustration subset opcodes: gradients, stops, stroke dashes, clips, and layers.
  final illustration = _words(<int>[
    18, // opCount
    0xAABBCCDD, 0x12345678,
    _f32(0.0), _f32(0.0), _f32(100.0), _f32(100.0),
    // 1: PushLayer(opacity=0.5, blur=2.0, dx=4.0, dy=6.0, shadowSigma=3.0, shadowColor=0xDC0000FF)
    NvSvgPicture.opPushLayer, _f32(0.5), _f32(2.0), _f32(4.0), _f32(6.0), _f32(3.0), 0xDC0000FF,
    // 2-5: clip rect + PushClip(evenOdd=1)
    NvSvgPicture.opMoveTo, _f32(10.0), _f32(10.0),
    NvSvgPicture.opLineTo, _f32(90.0), _f32(90.0),
    NvSvgPicture.opClose,
    NvSvgPicture.opPushClip, 1,
    // 6-8: linear gradient fill + 2 stops
    NvSvgPicture.opBeginLinearGradient, nvSvgGradientSlotFill, nvSvgSpreadReflect,
    _f32(0.0), _f32(0.0), _f32(100.0), _f32(0.0),
    _f32(1.0), _f32(0.0), _f32(0.0), _f32(1.0), _f32(0.0), _f32(0.0),
    NvSvgPicture.opGradientStop, _f32(0.0), 0xFF0000FF,
    NvSvgPicture.opGradientStop, _f32(1.0), 0xFFFF0000,
    // 9-11: radial gradient stroke + 2 stops
    NvSvgPicture.opBeginRadialGradient, nvSvgGradientSlotStroke, nvSvgSpreadRepeat,
    _f32(50.0), _f32(50.0), _f32(40.0), _f32(30.0), _f32(50.0), _f32(5.0),
    _f32(1.5), _f32(0.0), _f32(0.0), _f32(0.5), _f32(-25.0), _f32(25.0),
    NvSvgPicture.opGradientStop, _f32(0.0), 0xFF00FF00,
    NvSvgPicture.opGradientStop, _f32(1.0), 0xFFFFFFFF,
    // 12-13: stroke dash pair + offset
    NvSvgPicture.opStrokeDashPair, _f32(8.0), _f32(4.0),
    NvSvgPicture.opStrokeDashOffset, _f32(-2.0),
    // 14-16: path + PaintPath(fill+stroke gradients, butt cap, bevel join)
    NvSvgPicture.opMoveTo, _f32(0.0), _f32(0.0),
    NvSvgPicture.opLineTo, _f32(100.0), _f32(100.0),
    NvSvgPicture.opPaintPath,
    nvSvgPaintFill | nvSvgPaintStroke | nvSvgPaintFillGradient | nvSvgPaintStrokeGradient |
        nvSvgPaintStrokeCapButt | nvSvgPaintStrokeJoinBevel,
    0, 0, _f32(4.0),
    // 17-18: PopClip, PopLayer
    NvSvgPicture.opPopClip,
    NvSvgPicture.opPopLayer,
  ]);
  final illPadded = Uint8List(illustration.length + 7)..setRange(5, 5 + illustration.length, illustration);
  final illSliced = Uint8List.sublistView(illPadded, 5, 5 + illustration.length);
  final (illErr, illFlags) = NvSvgPicture.validateWithFlags(illSliced);
  c.eq(illErr, null, 'illustration stream validates');
  c.eq(
    illFlags,
    nvSvgPaintFill | nvSvgPaintStroke | nvSvgPaintFillGradient | nvSvgPaintStrokeGradient |
        nvSvgPaintStrokeCapButt | nvSvgPaintStrokeJoinBevel,
    'illustration seenFlags captures gradient and cap/join flags',
  );
  final illSink = _SvgLogSink();
  c.eq(NvSvgPicture.decode(illSliced, illSink), null, 'illustration stream decodes from offset subview');
  c.eq(illSink.events.length, 19, 'illustration header + 18 ops');
  c.eq(illSink.events[1], 'PL:0.5,2.0,4.0,6.0,3.0,${0xDC0000FF}', 'PushLayer args');
  c.eq(illSink.events[5], 'PC:1', 'PushClip evenOdd');
  c.eq(illSink.events[6], 'LG:0,1,0.0,0.0,100.0,0.0,1.0,0.0,0.0,1.0,0.0,0.0', 'BeginLinearGradient args');
  c.eq(illSink.events[7], 'GS:0.0,${0xFF0000FF}', 'GradientStop 0');
  c.eq(illSink.events[9], 'RG:1,2,50.0,50.0,40.0,30.0,50.0,5.0,1.5,0.0,0.0,0.5,-25.0,25.0', 'BeginRadialGradient args');
  c.eq(illSink.events[12], 'SD:8.0,4.0', 'StrokeDashPair args');
  c.eq(illSink.events[13], 'SO:-2.0', 'StrokeDashOffset args');
  c.eq(illSink.events[17], 'XC', 'PopClip');
  c.eq(illSink.events[18], 'XL', 'PopLayer');

  // Strict float validation on new illustration opcodes (negative non-neg fields, NaN coords).
  for (final (label, ops, expectedErr) in [
    (
      'negative radial r',
      <int>[
        NvSvgPicture.opBeginRadialGradient, 0, 0,
        _f32(0), _f32(0), _f32(-1.0), _f32(0), _f32(0), _f32(0),
        _f32(1), _f32(0), _f32(0), _f32(1), _f32(0), _f32(0),
      ],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative radial fr',
      <int>[
        NvSvgPicture.opBeginRadialGradient, 0, 0,
        _f32(0), _f32(0), _f32(10.0), _f32(0), _f32(0), _f32(-0.5),
        _f32(1), _f32(0), _f32(0), _f32(1), _f32(0), _f32(0),
      ],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative gradient stop offset',
      <int>[NvSvgPicture.opGradientStop, _f32(-0.1), 0xFF000000],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative dash on',
      <int>[NvSvgPicture.opStrokeDashPair, _f32(-1.0), _f32(2.0)],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative dash off',
      <int>[NvSvgPicture.opStrokeDashPair, _f32(2.0), _f32(-1.0)],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'NaN dash offset',
      <int>[NvSvgPicture.opStrokeDashOffset, _f32(double.nan)],
      NvSvgPictureError.nonFiniteFloat,
    ),
    (
      'negative layer opacity',
      <int>[NvSvgPicture.opPushLayer, _f32(-0.5), _f32(0), _f32(0), _f32(0), _f32(0), 0],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative layer blurSigma',
      <int>[NvSvgPicture.opPushLayer, _f32(1.0), _f32(-2.0), _f32(0), _f32(0), _f32(0), 0],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'negative layer shadowSigma',
      <int>[NvSvgPicture.opPushLayer, _f32(1.0), _f32(0), _f32(0), _f32(0), _f32(-1.0), 0],
      NvSvgPictureError.negativeFloat,
    ),
    (
      'Inf linear gradient matrix',
      <int>[
        NvSvgPicture.opBeginLinearGradient, 0, 0,
        _f32(0), _f32(0), _f32(10), _f32(0),
        _f32(double.infinity), _f32(0), _f32(0), _f32(1), _f32(0), _f32(0),
      ],
      NvSvgPictureError.nonFiniteFloat,
    ),
  ]) {
    final bad = _words(<int>[1, 0, 0, _f32(0), _f32(0), _f32(10), _f32(10), ...ops]);
    c.eq(NvSvgPicture.validate(bad), expectedErr, label);
  }
  c.eq(
    NvSvgPicture.validate(Uint8List.sublistView(illustration, 0, illustration.length - 4)),
    NvSvgPictureError.truncated,
    'truncated illustration stream',
  );

  // Helper parity with Rust nativeview_svg (rounding vectors loaded from native_paint.expect on VM).
  final vectors = roundingVectors ?? const <(int, int, int)>[(204, 153, 122), (128, 129, 65), (254, 1, 1)];
  for (final (tintA, alpha, want) in vectors) {
    final tint = 0x00C06020 | (tintA << 24);
    c.eq(nvSvgResolvePaint(alpha << 24, currentColor: true, tint: tint), 0x00C06020 | (want << 24), 'resolve tinted');
    c.eq(nvSvgResolvePaint(0xFF | (alpha << 24), currentColor: false, tint: tint), 0xFF | (alpha << 24), 'resolve fixed');
  }
  c.eq(nvSvgResolvePaint(77 << 24, currentColor: true), 77 << 24, 'resolve untinted currentColor');
  c.eq(nvSvgViewBoxTransform(10, -4, 20, 10, 100, 30), (3.0, -10.0, 12.0), 'viewBox wide');
  c.eq(nvSvgViewBoxTransform(10, -4, 20, 10, 40, 400), (2.0, -20.0, 198.0), 'viewBox tall');
  c.eq(nvSvgViewBoxTransform(10, -4, 20, 10, 0, 10), null, 'viewBox zero width');
  c.eq(nvSvgViewBoxTransform(10, -4, 20, 10, double.nan, 10), null, 'viewBox nan width');
}
