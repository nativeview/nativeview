import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_svg_flutter/nve_svg_flutter.dart';

/// `nve.svg` on Flutter: the shared cross-host fixture (`packages/modules/svg/tests/fixtures`)
/// painted through `dart:ui` paths, standalone and through [NveSvgTablePainter].
const String _fixtures = '../tests/fixtures';

Uint8List _picture() => File('$_fixtures/native_paint.svgpic').readAsBytesSync();

typedef _Rgba8 = (int, int, int, int);

List<String> _expectLines() => File('$_fixtures/native_paint.expect')
    .readAsLinesSync()
    .where((l) => l.trim().isNotEmpty && !l.startsWith('#'))
    .toList();

_Rgba8 _hex(String s) {
  final v = int.parse(s, radix: 16);
  return ((v >> 24) & 0xFF, (v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF);
}

int _fixtureTint() {
  final c = _hex(_expectLines().first.split(' ')[1]);
  return c.$1 | c.$2 << 8 | c.$3 << 16 | c.$4 << 24;
}

List<(int, int, _Rgba8, _Rgba8)> _expectations() => _expectLines().skip(1).map((l) {
      final f = l.trim().split(' ');
      expect(f, hasLength(4), reason: 'x y UNTINTED TINTED');
      return (int.parse(f[0]), int.parse(f[1]), _hex(f[2]), _hex(f[3]));
    }).toList();

_Rgba8 _straight(_Rgba8 p) {
  final a = p.$4;
  int un(int c) => a == 0 ? 0 : ((c * 255 + a ~/ 2) ~/ a).clamp(0, 255);
  return (un(p.$1), un(p.$2), un(p.$3), a);
}

Future<Uint8List> _rasterize(int width, int height, void Function(Canvas canvas) draw) async {
  final recorder = ui.PictureRecorder();
  draw(Canvas(recorder, Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble())));
  final picture = recorder.endRecording();
  final img = await picture.toImage(width, height);
  final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
  img.dispose();
  picture.dispose();
  return bytes!.buffer.asUint8List();
}

_Rgba8 _pixelAt(Uint8List rgba, int width, int x, int y) {
  final off = (y * width + x) * 4;
  return (rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
}

void _check(Uint8List px, int width, String label, {int offsetX = 0, bool tinted = false}) {
  for (final (x, y, untinted, tintedRgba) in _expectations()) {
    final got = _straight(_pixelAt(px, width, x + offsetX, y));
    final want = tinted ? tintedRgba : untinted;
    if (want.$4 == 0) {
      expect(got.$4, lessThanOrEqualTo(3), reason: '$label (${x + offsetX},$y) must stay untouched: $got');
    } else {
      final near = [(got.$1, want.$1), (got.$2, want.$2), (got.$3, want.$3), (got.$4, want.$4)]
          .every((p) => (p.$1 - p.$2).abs() <= 3);
      expect(near, isTrue, reason: '$label (${x + offsetX},$y) = $got, want $want');
    }
  }
}

NveSceneTree _svgScene({required int resourceId, int? tint, int slot = 20, bool setPrimary = true}) {
  const schema = Key64(0x1234, 0x5678);
  const cap = 3; // 0: null, 1: root, 2: svg
  final rows = Uint32List(cap * nodeRowWords);
  // root (node 1) -> child [2]
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = (primarySlotNone << 8) | (1 << 24);
  // svg (node 2)
  rows[2 * nodeRowWords + (slot >>> 5)] |= 1 << (slot & 31);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 7] = (((setPrimary ? slot : primarySlotNone) & 0xFF) << 8) | (1 << 24);

  final rects = Float32List(cap * layoutRectFloats)
    ..setAll(1 * layoutRectFloats, [0, 0, 200, 100])
    ..setAll(2 * layoutRectFloats, [50, 0, 100, 100]);

  final svgRow = Uint32List.fromList(SvgTable.defaults);
  svgRow[SvgTable.picture.word] = resourceId;
  if (tint != null) {
    svgRow[SvgTable.tint.word] |= 1 << SvgTable.tint.shift;
    svgRow[SvgTable.tint.valWord] = tint & 0xFFFFFFFF;
  }
  final svgTable = TableReader.sparse(
    key: SvgTable.key,
    slot: slot,
    words: SvgTable.words,
    rows: ByteData.sublistView(svgRow),
    owners: const [2],
  );
  return NveSceneTree(SceneReader(
    expectedSchema: schema,
    schemaHash: schema,
    frameId: const Key64(1, 0),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: Uint8List(0),
    childrenSlab: Uint32List.fromList([2]),
    dirtyIndices: Uint32List(0),
    removedIds: Uint32List(0),
    tables: [svgTable],
    facts: sceneFactEntries(topLayerStates: Uint8List(cap), boxKinds: Uint8List(cap)),
  ));
}

void main() {
  test('fixture paints fill rules, true curves, strokes, and meet aspect', () async {
    final bytes = _picture();
    var drawn = false;
    final square = await _rasterize(
        100, 100, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    _check(square, 100, 'flutter 100x100');
    final wide = await _rasterize(
        200, 100, (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 100), bytes));
    _check(wide, 200, 'flutter 200x100', offsetX: 50);
    expect(_pixelAt(wide, 200, 20, 20).$4, 0, reason: 'letterbox stays empty');
    final doubled = await _rasterize(
        200, 200, (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 200), bytes));
    final stroke = _pixelAt(doubled, 200, 50, 117);
    expect((stroke.$1, stroke.$2, stroke.$3), (0, 0, 0));
    expect((stroke.$4 - 153).abs(), lessThanOrEqualTo(3));
    expect(_pixelAt(doubled, 200, 50, 127).$4, 0);
  });

  test('tint reaches only currentColor paints, keeping their opacity', () async {
    final px = await _rasterize(100, 100,
        (c) => NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), _picture(), tint: _fixtureTint()));
    _check(px, 100, 'flutter tint', tinted: true);
  });

  test('implicit figures start at the current point; a bare Close paints nothing', () async {
    final w = BytesBuilder();
    void u32(int v) => w.add((ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List());
    void f32(double v) => w.add((ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List());
    u32(8);
    u32(0);
    u32(0);
    [0.0, 0.0, 10.0, 10.0].forEach(f32);
    u32(2); f32(10); f32(0);
    u32(2); f32(10); f32(10);
    u32(5);
    u32(2); f32(10); f32(10);
    u32(2); f32(0); f32(10);
    u32(6); u32(1); u32(0xFF0000FF); u32(0); f32(0);
    u32(5);
    u32(6); u32(1); u32(0xFF00FF00); u32(0); f32(0);
    final bytes = w.toBytes();
    expect(NveSvgPicture.validate(bytes), isNull);
    var drawn = false;
    final px = await _rasterize(
        100, 100, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    for (final (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)]) {
      expect(_pixelAt(px, 100, x, y), (255, 0, 0, 255), reason: '($x,$y) must be opaque red');
    }
  });

  test('one painter reuses its path across paints', () async {
    final painter = NveSvgPicturePainter();
    final bytes = _picture();
    final first = await _rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    final second = await _rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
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
    for (final bad in [
      Uint8List(0),
      Uint8List.sublistView(good, 0, good.length - 4),
      unknownOp,
      Uint8List.fromList([...good, 0, 0, 0, 0]),
    ]) {
      var drawn = true;
      final px = await _rasterize(20, 20, (c) => drawn = NveSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 20, 20), bad));
      expect(drawn, isFalse);
      expect(_pixelAt(px, 20, 10, 10).$4, 0);
    }
  });

  test('NveSvgTablePainter draws the picture with tint through NveScenePainter', () async {
    final scenePainter = NveScenePainter(tablePainters: <NveTablePainter>[NveSvgTablePainter()]);
    final resources = _Resources({7: (SvgTable.pictureResourceKind, _picture())});

    final plain = await _rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7), Offset.zero, resources: resources),
    );
    _check(plain, 200, 'scene svg', offsetX: 50);

    final tinted = await _rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7, tint: _fixtureTint()), Offset.zero, resources: resources),
    );
    _check(tinted, 200, 'scene svg tint', offsetX: 50, tinted: true);

    final foreign = _Resources({7: (constId('nve.res.foreign'), _picture())});
    final none = await _rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7), Offset.zero, resources: foreign),
    );
    expect(_pixelAt(none, 200, 65, 15).$4, 0, reason: 'a foreign resource kind paints nothing');

    // Bare NveScenePainter has zero built-in svg knowledge.
    final bare = await _rasterize(
      200,
      100,
      (c) => NveScenePainter().paint(c, _svgScene(resourceId: 7), Offset.zero, resources: resources),
    );
    expect(_pixelAt(bare, 200, 65, 15).$4, 0, reason: 'unregistered NveScenePainter does not paint nve.svg');
    scenePainter.dispose();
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
