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

  @override
  void onBeginLinearGradient(int slot, int spread, double x1, double y1, double x2, double y2,
      double a, double b, double c, double d, double e, double f) =>
      events.add('LG:$slot,$spread');

  @override
  void onBeginRadialGradient(int slot, int spread, double cx, double cy, double r,
      double fx, double fy, double fr,
      double a, double b, double c, double d, double e, double f) =>
      events.add('RG:$slot,$spread');

  @override
  void onGradientStop(double offset, int color) => events.add('GS:$offset,$color');

  @override
  void onStrokeDashPair(double on, double off) => events.add('SD:$on,$off');

  @override
  void onStrokeDashOffset(double offset) => events.add('SO:$offset');

  @override
  void onPushClip(int evenOdd) => events.add('PC:$evenOdd');

  @override
  void onPopClip() => events.add('XC');

  @override
  void onPushLayer(double opacity, double blurSigma, double shadowDx, double shadowDy,
      double shadowSigma, int shadowColor) =>
      events.add('PL:$opacity,$blurSigma');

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
    ('unknown flag bit', 1 << 5, 0, 0),
    ('fill currentColor without fill', nvSvgPaintFillCurrentColor, 0, 0),
    ('stroke currentColor without stroke', nvSvgPaintStrokeCurrentColor, 0, 0),
    ('absent fill non-zero word', 0, 0xFF0000FF, 0),
    ('absent stroke non-zero word', 0, 0, 0xFF0000FF),
    ('fill currentColor non-zero rgb', nvSvgPaintFill | nvSvgPaintFillCurrentColor, 0xFF000001, 0),
    ('stroke currentColor non-zero rgb', nvSvgPaintStroke | nvSvgPaintStrokeCurrentColor, 0, 0xFF010000),
  ]) {
    final bad = _words(<int>[
      1, 0, 0, _f32(0), _f32(0), _f32(10), _f32(10),
      NvSvgPicture.opPaintPath, flags, fill, stroke, _f32(1.0),
    ]);
    c.eq(NvSvgPicture.validate(bad), NvSvgPictureError.invalidFlags, label);
  }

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
