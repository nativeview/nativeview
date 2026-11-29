import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_host/nve_svg_picture.generated.dart';

import 'src/test_support.dart';

/// `nve.svg` on Flutter: the shared cross-host fixture (`packages/modules/svg/tests/fixtures`)
/// painted through `dart:ui` paths, standalone and through the scene's `nve.svg` table painter.
const String _fixtures = '../../packages/modules/svg/tests/fixtures';

Uint8List _picture() => File('$_fixtures/native_paint.svgpic').readAsBytesSync();

List<(int, int, (int, int, int, int))> _expectations() => File('$_fixtures/native_paint.expect')
    .readAsLinesSync()
    .where((l) => l.trim().isNotEmpty && !l.startsWith('#'))
    .map((l) {
      final f = l.trim().split(' ');
      final v = int.parse(f[2], radix: 16);
      return (int.parse(f[0]), int.parse(f[1]), ((v >> 24) & 0xFF, (v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF));
    }).toList();

void _check(Uint8List px, int width, String label, {int offsetX = 0, (int, int, int, int)? tint}) {
  for (final (x, y, rgba) in _expectations()) {
    final got = pixelAt(px, width, x + offsetX, y);
    final want = rgba.$4 != 0 && tint != null ? tint : rgba;
    if (want.$4 == 0) {
      expect(got.$4, lessThanOrEqualTo(3), reason: '$label (${x + offsetX},$y) must stay untouched: $got');
    } else {
      final near = [(got.$1, want.$1), (got.$2, want.$2), (got.$3, want.$3), (got.$4, want.$4)]
          .every((p) => (p.$1 - p.$2).abs() <= 3);
      expect(near, isTrue, reason: '$label (${x + offsetX},$y) = $got, want $want');
    }
  }
}

void main() {
  test('fixture paints fill rules, true curves, strokes, and meet aspect', () async {
    final bytes = _picture();
    var drawn = false;
    final square = await rasterize(100, 100, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    _check(square, 100, 'flutter 100x100');
    final wide = await rasterize(200, 100, (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 100), bytes));
    _check(wide, 200, 'flutter 200x100', offsetX: 50);
    expect(pixelAt(wide, 200, 20, 20).$4, 0, reason: 'letterbox stays empty');
    final doubled = await rasterize(200, 200, (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 200), bytes));
    expect(pixelAt(doubled, 200, 50, 117), (0, 0, 255, 255), reason: 'strokes scale with the picture');
    expect(pixelAt(doubled, 200, 50, 127).$4, 0);
  });

  test('tint recolors only existing paints', () async {
    final px = await rasterize(100, 100,
        (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), _picture(), tint: packRgba(10, 120, 200)));
    _check(px, 100, 'flutter tint', tint: (10, 120, 200, 255));
  });

  test('view box transform matches nve_svg::view_box_transform', () {
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 100, 30), (3.0, -10.0, 12.0));
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 40, 400), (2.0, -20.0, 198.0));
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, 0, 10), isNull);
    expect(nveSvgViewBoxTransform(10, -4, 20, 10, double.nan, 10), isNull);
  });

  test('implicit figures start at the current point; a bare Close paints nothing', () async {
    // Hand-built (validator-legal, never parser-produced) stream in a `0 0 10 10` viewBox: a
    // segment at path start and one after `Close` each start an implicit figure at (0, 0), so the
    // two triangles cover the whole square.
    final w = BytesBuilder();
    void u32(int v) => w.add((ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List());
    void f32(double v) => w.add((ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List());
    u32(8);
    u32(0);
    u32(0);
    [0.0, 0.0, 10.0, 10.0].forEach(f32);
    u32(2); f32(10); f32(0); // LineTo at path start: implicit MoveTo (0, 0)
    u32(2); f32(10); f32(10);
    u32(5); // Close: current point back to (0, 0)
    u32(2); f32(10); f32(10); // LineTo after Close: implicit MoveTo (0, 0), not (10, 10)
    u32(2); f32(0); f32(10);
    u32(6); u32(1); u32(0xFF0000FF); u32(0); f32(0);
    u32(5); // bare Close
    u32(6); u32(1); u32(0xFF00FF00); u32(0); f32(0);
    final bytes = w.toBytes();
    expect(NveSvgPicture.validate(bytes), isNull);
    var drawn = false;
    final px = await rasterize(100, 100, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    for (final (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)]) {
      expect(pixelAt(px, 100, x, y), (255, 0, 0, 255), reason: '($x,$y) must be opaque red');
    }
  });

  test('one painter reuses its path across paints', () async {
    final painter = NveSvgPicturePainter();
    final bytes = _picture();
    final first = await rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    final second = await rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    _check(first, 100, 'flutter reuse 1');
    _check(second, 100, 'flutter reuse 2');
    expect(second, first);
  });

  test('a zero viewBox extent is rejected as nonPositiveFloat', () {
    final zeroWidth = Uint8List.fromList(_picture())..setRange(20, 24, [0, 0, 0, 0]);
    expect(NveSvgPicture.validate(zeroWidth), NveSvgPictureError.nonPositiveFloat);
    final negZeroHeight = Uint8List.fromList(_picture())..setRange(24, 28, [0, 0, 0, 0x80]);
    expect(NveSvgPicture.validate(negZeroHeight), NveSvgPictureError.nonPositiveFloat);
  });

  test('hostile payloads paint nothing', () async {
    final good = _picture();
    final unknownOp = Uint8List.fromList(good)..[28] = 77;
    for (final bad in [Uint8List(0), Uint8List.sublistView(good, 0, good.length - 4), unknownOp, Uint8List.fromList([...good, 0, 0, 0, 0])]) {
      var drawn = true;
      final px = await rasterize(20, 20, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 20, 20), bad));
      expect(drawn, isFalse);
      expect(pixelAt(px, 20, 10, 10).$4, 0);
    }
  });

  test('scene nve.svg table painter draws the picture with its tint', () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 100));
    final svgNode = b.node(const Rect.fromLTWH(50, 0, 100, 100), parent: root);
    final shape = TableShape(NveSvgTablePainter.key, 3, true, const [0, 0, 0]);
    b.bits(shape, svgNode, NveSvgTablePainter.picture, 7);
    final resources = _Resources({7: (svgPictureResourceKind, _picture())});
    final plain = await rasterize(200, 100, (c) => NveScenePainter().paint(c, b.tree(), Offset.zero, resources: resources));
    _check(plain, 200, 'scene svg', offsetX: 50);
    b
      ..bits(shape, svgNode, NveSvgTablePainter.tint, 1)
      ..bits(shape, svgNode, FieldSpec(2, FieldKind.u32), packRgba(200, 30, 90));
    final tinted = await rasterize(200, 100, (c) => NveScenePainter().paint(c, b.tree(), Offset.zero, resources: resources));
    _check(tinted, 200, 'scene svg tint', offsetX: 50, tint: (200, 30, 90, 255));
    final foreign = _Resources({7: (drawListResourceKind, _picture())});
    final none = await rasterize(200, 100, (c) => NveScenePainter().paint(c, b.tree(), Offset.zero, resources: foreign));
    expect(pixelAt(none, 200, 65, 15).$4, 0, reason: 'a foreign resource kind paints nothing');
  });
}

final class _Resources implements NveSceneResources {
  _Resources(this.map);

  final Map<int, (Key64, Uint8List)> map;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = map[resourceId];
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}
