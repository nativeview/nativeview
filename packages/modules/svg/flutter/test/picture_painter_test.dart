import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'src/stream_builder.dart';

/// `nv.svg` on Flutter: the shared cross-host fixture (`packages/modules/svg/tests/fixtures`)
/// painted through `dart:ui` paths, standalone and through [NvSvgTablePainter].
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

List<(int, int, _Rgba8, _Rgba8)> _expectations() => _expectLines().skip(1).where((l) => !l.startsWith('round ')).map((l) {
      final f = l.trim().split(' ');
      expect(f, hasLength(4), reason: 'x y UNTINTED TINTED');
      return (int.parse(f[0]), int.parse(f[1]), _hex(f[2]), _hex(f[3]));
    }).toList();

_Rgba8 _straight(_Rgba8 p) {
  final a = p.$4;
  int un(int c) => a == 0 ? 0 : ((c * 255 + a ~/ 2) ~/ a).clamp(0, 255);
  return (un(p.$1), un(p.$2), un(p.$3), a);
}

final _svgShape = TableShape(SvgTable.key, SvgTable.words, !SvgTable.dense, SvgTable.defaults);

void _check(Uint8List px, int width, String label, {int offsetX = 0, bool tinted = false}) {
  for (final (x, y, untinted, tintedRgba) in _expectations()) {
    final got = _straight(pixelAt(px, width, x + offsetX, y));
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

Uint8List _svgBytes(int opCount, double vw, double vh, void Function(void Function(int) u32, void Function(double) f32) body) {
  final w = BytesBuilder();
  void u32(int v) => w.add((ByteData(4)..setUint32(0, v, Endian.little)).buffer.asUint8List());
  void f32(double v) => w.add((ByteData(4)..setFloat32(0, v, Endian.little)).buffer.asUint8List());
  u32(opCount);
  u32(0);
  u32(0);
  f32(0.0); f32(0.0); f32(vw); f32(vh);
  body(u32, f32);
  return w.toBytes();
}

NvSceneTree _svgScene({
  required int resourceId,
  int? tint,
  int? parentTextColor,
  double borderRadius = 0.0,
  Rect svgRect = const Rect.fromLTWH(50, 0, 100, 100),
  Rect rootRect = const Rect.fromLTWH(0, 0, 200, 100),
  int slot = 20,
  bool setPrimary = true,
}) {
  final b = SceneBuilder();
  final root = b.node(rootRect);
  final svgNode = b.node(svgRect, parent: root);
  b
    ..pinSlot(_svgShape, slot)
    ..bits(_svgShape, svgNode, SvgTable.picture, resourceId);
  if (parentTextColor != null) {
    b
      ..bits(typographyShape, root, TypographyTable.color, parentTextColor)
      ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color]);
  }
  if (tint != null) {
    b.optBits(_svgShape, svgNode, SvgTable.tint, tint);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, svgNode, VisualTable.borderRadius, borderRadius);
  }
  if (setPrimary) {
    b.primarySlot(svgNode, slot);
  }
  return b.tree();
}

void main() {
  test('fixture paints fill rules, true curves, strokes, and meet aspect', () async {
    final bytes = _picture();
    var drawn = false;
    final square = await rasterize(
        100, 100, (c) => drawn = NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    _check(square, 100, 'flutter 100x100');
    final wide = await rasterize(
        200, 100, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 100), bytes));
    _check(wide, 200, 'flutter 200x100', offsetX: 50);
    expect(pixelAt(wide, 200, 20, 20).$4, 0, reason: 'letterbox stays empty');
    final doubled = await rasterize(
        200, 200, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 200, 200), bytes));
    final stroke = pixelAt(doubled, 200, 50, 117);
    expect((stroke.$1, stroke.$2, stroke.$3), (0, 0, 0));
    expect((stroke.$4 - 153).abs(), lessThanOrEqualTo(3));
    expect(pixelAt(doubled, 200, 50, 127).$4, 0);
  });

  test('tint reaches only currentColor paints, keeping their opacity', () async {
    final px = await rasterize(100, 100,
        (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), _picture(), tint: _fixtureTint()));
    _check(px, 100, 'flutter tint', tinted: true);
  });

  test('implicit figures start at the current point; a bare Close paints nothing', () async {
    final bytes = _svgBytes(8, 10.0, 10.0, (u32, f32) {
      u32(NvSvgPicture.opLineTo); f32(10); f32(0);
      u32(NvSvgPicture.opLineTo); f32(10); f32(10);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opLineTo); f32(10); f32(10);
      u32(NvSvgPicture.opLineTo); f32(0); f32(10);
      u32(NvSvgPicture.opPaintPath); u32(nvSvgPaintFill); u32(0xFF0000FF); u32(0); f32(0);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opPaintPath); u32(nvSvgPaintFill); u32(0xFF00FF00); u32(0); f32(0);
    });
    expect(NvSvgPicture.validate(bytes), isNull);
    var drawn = false;
    final px = await rasterize(
        100, 100, (c) => drawn = NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    expect(drawn, isTrue);
    for (final (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)]) {
      expect(pixelAt(px, 100, x, y), (255, 0, 0, 255), reason: '($x,$y) must be opaque red');
    }
  });

  test('one painter reuses its path across paints and resets trailing unpainted path ops', () async {
    final painter = NvSvgPicturePainter();
    final bytes = _picture();
    final first = await rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    final second = await rasterize(100, 100, (c) => painter.paint(c, const Rect.fromLTWH(0, 0, 100, 100), bytes));
    _check(first, 100, 'flutter reuse 1');
    _check(second, 100, 'flutter reuse 2');
    expect(second, first);

    // Regression: stream with trailing unpainted path ops covering top-left must NOT contaminate
    // the next SVG painted by the same reused NvSvgTablePainter.
    final unpaintedTopLeft = _svgBytes(5, 10.0, 10.0, (u32, f32) {
      u32(NvSvgPicture.opMoveTo); f32(0); f32(0);
      u32(NvSvgPicture.opLineTo); f32(5); f32(0);
      u32(NvSvgPicture.opLineTo); f32(5); f32(5);
      u32(NvSvgPicture.opLineTo); f32(0); f32(5);
      u32(NvSvgPicture.opClose);
      // Intentionally NO trailing opPaintPath!
    });
    final bottomRightSquare = _svgBytes(6, 10.0, 10.0, (u32, f32) {
      u32(NvSvgPicture.opMoveTo); f32(6); f32(6);
      u32(NvSvgPicture.opLineTo); f32(10); f32(6);
      u32(NvSvgPicture.opLineTo); f32(10); f32(10);
      u32(NvSvgPicture.opLineTo); f32(6); f32(10);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opPaintPath); u32(nvSvgPaintFill); u32(packRgba(0, 0, 255)); u32(0); f32(0);
    });
    expect(NvSvgPicture.validate(unpaintedTopLeft), isNull);
    expect(NvSvgPicture.validate(bottomRightSquare), isNull);

    final tablePainter = NvSvgTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[tablePainter]);
    final resources = InMemorySceneResources({
      1: (SvgTable.pictureResourceKind, unpaintedTopLeft),
      2: (SvgTable.pictureResourceKind, bottomRightSquare),
    });

    await rasterize(100, 100, (c) {
      final saves = c.getSaveCount();
      scenePainter.paint(
        c,
        _svgScene(resourceId: 1, svgRect: const Rect.fromLTWH(0, 0, 100, 100), rootRect: const Rect.fromLTWH(0, 0, 100, 100)),
        Offset.zero,
        resources: resources,
      );
      expect(c.getSaveCount(), saves);
    });
    final afterSecond = await rasterize(100, 100, (c) {
      final saves = c.getSaveCount();
      scenePainter.paint(
        c,
        _svgScene(resourceId: 2, svgRect: const Rect.fromLTWH(0, 0, 100, 100), rootRect: const Rect.fromLTWH(0, 0, 100, 100)),
        Offset.zero,
        resources: resources,
      );
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(afterSecond, 100, 80, 80), (0, 0, 255, 255), reason: 'second SVG bottom-right painted');
    expect(pixelAt(afterSecond, 100, 20, 20).$4, 0, reason: 'stale unpainted path from first SVG must not leak');
    scenePainter.dispose();
  });

  test('borderRadius clips SVG corners both directly and through NvSvgTablePainter', () async {
    final fullRed = _svgBytes(6, 10.0, 10.0, (u32, f32) {
      u32(NvSvgPicture.opMoveTo); f32(0); f32(0);
      u32(NvSvgPicture.opLineTo); f32(10); f32(0);
      u32(NvSvgPicture.opLineTo); f32(10); f32(10);
      u32(NvSvgPicture.opLineTo); f32(0); f32(10);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opPaintPath); u32(nvSvgPaintFill); u32(packRgba(255, 0, 0)); u32(0); f32(0);
    });

    final directPx = await rasterize(
      100,
      100,
      (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), fullRed, borderRadius: 25.0),
    );
    expect(pixelAt(directPx, 100, 50, 50), (255, 0, 0, 255), reason: 'center painted');
    expect(pixelAt(directPx, 100, 2, 2).$4, 0, reason: 'top-left corner clipped by borderRadius');
    expect(pixelAt(directPx, 100, 97, 97).$4, 0, reason: 'bottom-right corner clipped by borderRadius');

    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[NvSvgTablePainter()]);
    final resources = InMemorySceneResources({3: (SvgTable.pictureResourceKind, fullRed)});
    final tablePx = await rasterize(
      100,
      100,
      (c) => scenePainter.paint(
        c,
        _svgScene(
          resourceId: 3,
          borderRadius: 25.0,
          svgRect: const Rect.fromLTWH(0, 0, 100, 100),
          rootRect: const Rect.fromLTWH(0, 0, 100, 100),
        ),
        Offset.zero,
        resources: resources,
      ),
    );
    expect(pixelAt(tablePx, 100, 50, 50), (255, 0, 0, 255));
    expect(pixelAt(tablePx, 100, 2, 2).$4, 0, reason: 'NvSvgTablePainter forwards VisualTable.borderRadius');
    scenePainter.dispose();
  });

  test('a zero viewBox extent is rejected as nonPositiveFloat', () {
    final zeroWidth = Uint8List.fromList(_picture())..setRange(20, 24, [0, 0, 0, 0]);
    expect(NvSvgPicture.validate(zeroWidth), NvSvgPictureError.nonPositiveFloat);
    final negZeroHeight = Uint8List.fromList(_picture())..setRange(24, 28, [0, 0, 0, 0x80]);
    expect(NvSvgPicture.validate(negZeroHeight), NvSvgPictureError.nonPositiveFloat);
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
      final px = await rasterize(20, 20, (c) => drawn = NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 20, 20), bad));
      expect(drawn, isFalse);
      expect(pixelAt(px, 20, 10, 10).$4, 0);
    }
  });

  test('NvSvgTablePainter draws the picture with tint through NvScenePainter', () async {
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[NvSvgTablePainter()]);
    final resources = InMemorySceneResources({7: (SvgTable.pictureResourceKind, _picture())});

    final plain = await rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7), Offset.zero, resources: resources),
    );
    _check(plain, 200, 'scene svg', offsetX: 50);

    final tinted = await rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7, tint: _fixtureTint()), Offset.zero, resources: resources),
    );
    _check(tinted, 200, 'scene svg tint', offsetX: 50, tinted: true);

    final foreign = InMemorySceneResources({7: (constId('nv.res.foreign'), _picture())});
    final none = await rasterize(
      200,
      100,
      (c) => scenePainter.paint(c, _svgScene(resourceId: 7), Offset.zero, resources: foreign),
    );
    expect(pixelAt(none, 200, 65, 15).$4, 0, reason: 'a foreign resource kind paints nothing');

    // Bare NvScenePainter has zero built-in svg knowledge.
    final bare = await rasterize(
      200,
      100,
      (c) => NvScenePainter().paint(c, _svgScene(resourceId: 7), Offset.zero, resources: resources),
    );
    expect(pixelAt(bare, 200, 65, 15).$4, 0, reason: 'unregistered NvScenePainter does not paint nv.svg');
    scenePainter.dispose();
  });

  test('untinted currentColor inherits ancestor TypographyTable.color and explicit tint overrides it', () async {
    final ccSquare = _svgBytes(6, 10.0, 10.0, (u32, f32) {
      u32(NvSvgPicture.opMoveTo); f32(0); f32(0);
      u32(NvSvgPicture.opLineTo); f32(10); f32(0);
      u32(NvSvgPicture.opLineTo); f32(10); f32(10);
      u32(NvSvgPicture.opLineTo); f32(0); f32(10);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opPaintPath);
      u32(nvSvgPaintFill | nvSvgPaintFillCurrentColor);
      u32(0xFF << 24);
      u32(0);
      f32(0);
    });
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[NvSvgTablePainter()]);
    final resources = InMemorySceneResources({8: (SvgTable.pictureResourceKind, ccSquare)});
    final inheritedGreen = packRgba(0, 200, 80);
    final explicitBlue = packRgba(0, 100, 255);

    final inheritedPx = await rasterize(
      100,
      100,
      (c) => scenePainter.paint(
        c,
        _svgScene(
          resourceId: 8,
          parentTextColor: inheritedGreen,
          svgRect: const Rect.fromLTWH(0, 0, 100, 100),
          rootRect: const Rect.fromLTWH(0, 0, 100, 100),
        ),
        Offset.zero,
        resources: resources,
      ),
    );
    expect(pixelAt(inheritedPx, 100, 50, 50), (0, 200, 80, 255), reason: 'untinted currentColor inherits text color');

    final overriddenPx = await rasterize(
      100,
      100,
      (c) => scenePainter.paint(
        c,
        _svgScene(
          resourceId: 8,
          parentTextColor: inheritedGreen,
          tint: explicitBlue,
          svgRect: const Rect.fromLTWH(0, 0, 100, 100),
          rootRect: const Rect.fromLTWH(0, 0, 100, 100),
        ),
        Offset.zero,
        resources: resources,
      ),
    );
    expect(pixelAt(overriddenPx, 100, 50, 50), (0, 100, 255, 255), reason: 'explicit tint overrides inherited text color');
    scenePainter.dispose();
  });

  test('NvSvgTablePainter caches hasCurrentColor across fresh Uint8List wrappers by (resourceId, version)', () async {
    final raw = _picture();
    final resources = _CopyingSceneResources(11, SvgTable.pictureResourceKind, raw);
    final tablePainter = NvSvgTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[tablePainter]);
    final tree = _svgScene(resourceId: 11);

    await rasterize(200, 100, (c) => scenePainter.paint(c, tree, Offset.zero, resources: resources));
    expect(tablePainter.validateCount, 1);

    // Second and third paints receive brand-new `Uint8List.fromList(...)` wrappers (just like
    // live FFI `asTypedList`) and must hit the `(resourceId, version)` cache without re-validating.
    await rasterize(200, 100, (c) => scenePainter.paint(c, tree, Offset.zero, resources: resources));
    await rasterize(200, 100, (c) => scenePainter.paint(c, tree, Offset.zero, resources: resources));
    expect(resources.calls, 3);
    expect(tablePainter.validateCount, 1, reason: 'fresh Uint8List wrappers must hit (resourceId, version) cache');
    scenePainter.dispose();
  });

  test('mirror_directional flips horizontally only under RTL layout_direction', () async {
    final leftBar = _svgBytes(6, 24.0, 24.0, (u32, f32) {
      u32(NvSvgPicture.opMoveTo); f32(0); f32(0);
      u32(NvSvgPicture.opLineTo); f32(6); f32(0);
      u32(NvSvgPicture.opLineTo); f32(6); f32(24);
      u32(NvSvgPicture.opLineTo); f32(0); f32(24);
      u32(NvSvgPicture.opClose);
      u32(NvSvgPicture.opPaintPath); u32(nvSvgPaintFill); u32(packRgba(255, 0, 0)); u32(0); f32(0);
    });
    // 48x24 box: 24x24 viewBox sits at x 12..36 -> left bar at 12..18 (LTR) or 30..36 (RTL mirrored).
    final ltrPx = await rasterize(
      48,
      24,
      (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 48, 24), leftBar, mirror: false),
    );
    expect(pixelAt(ltrPx, 48, 14, 12), (255, 0, 0, 255));
    expect(pixelAt(ltrPx, 48, 33, 12).$4, 0);

    final rtlPx = await rasterize(
      48,
      24,
      (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 48, 24), leftBar, mirror: true),
    );
    expect(pixelAt(rtlPx, 48, 33, 12), (255, 0, 0, 255));
    expect(pixelAt(rtlPx, 48, 14, 12).$4, 0);
  });

  test('linear gradients render horizontal, rotated Affine2D, and Pad/Reflect/Repeat spread modes', () async {
    final horiz = (SvgStreamBuilder(100, 100)
          ..linearGradient(
            x1: 0, y1: 0, x2: 100, y2: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final hPx = await rasterize(
      100, 100,
      (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), horiz),
    );
    expect(pixelAt(hPx, 100, 2, 50).$1, greaterThan(240));
    expect(pixelAt(hPx, 100, 2, 50).$3, lessThan(15));
    expect((pixelAt(hPx, 100, 50, 50).$1 - 128).abs(), lessThanOrEqualTo(6));
    expect((pixelAt(hPx, 100, 50, 50).$3 - 128).abs(), lessThanOrEqualTo(6));
    expect(pixelAt(hPx, 100, 98, 50).$3, greaterThan(240));

    // 90-degree rotation matrix(0 1 -1 0 100 0): maps (0,0)->(100,0) and (100,0)->(100,100),
    // turning a horizontal gradient into a vertical top-red -> bottom-blue gradient.
    final rotated = (SvgStreamBuilder(100, 100)
          ..linearGradient(
            x1: 0, y1: 0, x2: 100, y2: 0,
            a: 0, b: 1, c: -1, d: 0, e: 100, f: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final rotPx = await rasterize(
      100, 100,
      (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), rotated),
    );
    expect(pixelAt(rotPx, 100, 15, 2).$1, greaterThan(240));
    expect(pixelAt(rotPx, 100, 15, 2), pixelAt(rotPx, 100, 85, 2));
    expect(pixelAt(rotPx, 100, 15, 98).$3, greaterThan(240));

    Uint8List makeSpread(int spread) => (SvgStreamBuilder(100, 40)
          ..linearGradient(
            spread: spread, x1: 20, y1: 0, x2: 40, y2: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 40)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final padPx = await rasterize(100, 40, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 40), makeSpread(nvSvgSpreadPad)));
    final reflPx = await rasterize(100, 40, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 40), makeSpread(nvSvgSpreadReflect)));
    final repPx = await rasterize(100, 40, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 40), makeSpread(nvSvgSpreadRepeat)));

    expect(pixelAt(padPx, 100, 5, 20), (255, 0, 0, 255));
    expect(pixelAt(padPx, 100, 60, 20), (0, 0, 255, 255));
    expect(pixelAt(reflPx, 100, 60, 20).$1, greaterThan(235));
    expect(pixelAt(reflPx, 100, 80, 20).$3, greaterThan(235));
    expect(pixelAt(repPx, 100, 41, 20).$1, greaterThan(220));
    expect(pixelAt(repPx, 100, 59, 20).$3, greaterThan(220));
    expect(pixelAt(repPx, 100, 61, 20).$1, greaterThan(220));
  });

  test('radial gradients support focal circles and elliptical Affine2D transforms', () async {
    final focal = (SvgStreamBuilder(100, 100)
          ..radialGradient(
            cx: 50, cy: 50, r: 40, fx: 30, fy: 50, fr: 10,
            stops: [(0.0, packRgba(255, 255, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final fPx = await rasterize(100, 100, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), focal));
    expect(pixelAt(fPx, 100, 35, 50).$1, greaterThan(245));
    expect(pixelAt(fPx, 100, 35, 50).$2, greaterThan(245));
    expect(pixelAt(fPx, 100, 35, 50).$3, lessThan(10));
    expect(pixelAt(fPx, 100, 70, 50).$3, greaterThan(120));
    expect(pixelAt(fPx, 100, 95, 50), (0, 0, 255, 255));

    // Scale(1.6, 0.5) about (50,50): rx=48 horizontally, ry=15 vertically.
    final ellipse = (SvgStreamBuilder(100, 100)
          ..radialGradient(
            cx: 50, cy: 50, r: 30, a: 1.6, d: 0.5, e: -30, f: 25,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final ePx = await rasterize(100, 100, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), ellipse));
    expect(pixelAt(ePx, 100, 74, 50).$1, greaterThan(100));
    expect(pixelAt(ePx, 100, 74, 50).$3, greaterThan(100));
    expect(pixelAt(ePx, 100, 50, 74), (0, 0, 255, 255));
  });

  test('gradient stroke and dashed stroke with dashOffset render dashes and transparent gaps', () async {
    Uint8List makeDashed(double offset) => (SvgStreamBuilder(100, 40)
          ..linearGradient(
            slot: nvSvgGradientSlotStroke,
            x1: 0, y1: 20, x2: 100, y2: 20,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..dash([(12.0, 8.0)], offset: offset)
          ..moveTo(0, 20)
          ..lineTo(100, 20)
          ..paintPath(
            flags: nvSvgPaintStroke | nvSvgPaintStrokeGradient | nvSvgPaintStrokeCapButt | nvSvgPaintStrokeJoinMiter,
            strokeWidth: 8.0,
          ))
        .build();

    final d0 = await rasterize(100, 40, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 40), makeDashed(0.0)));
    expect(pixelAt(d0, 100, 6, 20).$1, greaterThan(220));
    expect(pixelAt(d0, 100, 16, 20).$4, 0, reason: 'gap at x=16 must be transparent');
    expect(pixelAt(d0, 100, 86, 20).$3, greaterThan(200));
    expect(pixelAt(d0, 100, 36, 20).$4, 0, reason: 'gap at x=36 must be transparent');

    final d6 = await rasterize(100, 40, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 40), makeDashed(6.0)));
    expect(pixelAt(d6, 100, 3, 20).$1, greaterThan(230));
    expect(pixelAt(d6, 100, 10, 20).$4, 0, reason: 'shifted gap at x=10 must be transparent');
    expect(pixelAt(d6, 100, 20, 20).$1, greaterThan(180));
  });

  test('nested NonZero and EvenOdd clip paths clip a gradient rect', () async {
    final clipped = (SvgStreamBuilder(100, 100)
          ..rect(10, 10, 80, 80)
          ..pushClip(evenOdd: false)
          ..rect(20, 20, 60, 60)
          ..rect(35, 35, 30, 30)
          ..pushClip(evenOdd: true)
          ..linearGradient(
            x1: 0, y1: 0, x2: 100, y2: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 255, 0))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient)
          ..popClip()
          ..popClip())
        .build();
    final px = await rasterize(100, 100, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), clipped));
    expect(pixelAt(px, 100, 5, 5).$4, 0);
    expect(pixelAt(px, 100, 15, 15).$4, 0);
    expect(pixelAt(px, 100, 50, 50).$4, 0, reason: 'even-odd donut hole must stay unclipped');
    expect(pixelAt(px, 100, 25, 50).$1, greaterThan(170));
    expect(pixelAt(px, 100, 75, 50).$2, greaterThan(170));
  });

  test('group opacity, Gaussian blur, and drop-shadow layers composite cleanly', () async {
    // 1. Group opacity isolates overlapping red & blue squares (zero red bleed in overlap).
    final groupOp = (SvgStreamBuilder(100, 100)
          ..pushLayer(opacity: 0.5)
          ..rect(10, 10, 60, 60)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 0, 0))
          ..rect(30, 30, 60, 60)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(0, 0, 255))
          ..popLayer())
        .build();
    final opPx = await rasterize(100, 100, (c) {
      c.drawColor(const Color(0xFF000000), BlendMode.src);
      NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), groupOp);
    });
    expect((pixelAt(opPx, 100, 18, 18).$1 - 128).abs(), lessThanOrEqualTo(4));
    expect(pixelAt(opPx, 100, 50, 50).$1, 0, reason: 'overlap must not double-blend red beneath blue');
    expect((pixelAt(opPx, 100, 50, 50).$3 - 128).abs(), lessThanOrEqualTo(4));

    // 2. Gaussian blur produces halo outside [30..70].
    final blurred = (SvgStreamBuilder(100, 100)
          ..pushLayer(blurSigma: 4.0)
          ..rect(30, 30, 40, 40)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 255, 255))
          ..popLayer())
        .build();
    final blurPx = await rasterize(100, 100, (c) {
      c.drawColor(const Color(0xFF000000), BlendMode.src);
      NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), blurred);
    });
    expect(pixelAt(blurPx, 100, 50, 50).$1, greaterThan(245));
    expect(pixelAt(blurPx, 100, 26, 50).$1, inInclusiveRange(15, 200));
    expect(pixelAt(blurPx, 100, 2, 50), (0, 0, 0, 255));

    // 3. Drop shadow renders offset red shadow behind crisp blue foreground.
    final shadowed = (SvgStreamBuilder(100, 100)
          ..pushLayer(shadowDx: 14, shadowDy: 16, shadowSigma: 4, shadowColor: packRgba(255, 0, 0, 220))
          ..rect(20, 20, 40, 40)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(0, 0, 255))
          ..popLayer())
        .build();
    final shPx = await rasterize(100, 100, (c) {
      c.drawColor(const Color(0xFF000000), BlendMode.src);
      NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 100), shadowed);
    });
    expect(pixelAt(shPx, 100, 40, 40), (0, 0, 255, 255));
    expect(pixelAt(shPx, 100, 68, 70).$1, greaterThan(120));
    expect(pixelAt(shPx, 100, 68, 70).$3, 0);
  });
}

final class _CopyingSceneResources implements NvSceneResources {
  _CopyingSceneResources(this.id, this.kind, this.bytes);

  final int id;
  final Key64 kind;
  final Uint8List bytes;
  int calls = 0;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    calls++;
    if (resourceId != id || expectedKind != kind) return null;
    return Uint8List.fromList(bytes);
  }
}
