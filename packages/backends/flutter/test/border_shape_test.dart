import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

const _white = (255, 255, 255, 255);
const _red = (255, 0, 0, 255);
const _green = (0, 255, 0, 255);
const _blue = (0, 0, 255, 255);

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);
  void finish() => stopRecordingIfNeeded();
}

/// Encodes `BoxShape::None` (`TAG_NONE = 0`, 1 word).
Uint8List _encodeBoxShapeNone() {
  final out = Uint8List(4);
  ByteData.sublistView(out).setUint32(0, 0, Endian.little);
  return out;
}

/// Encodes `BoxShape::RoundedPolygon` (`TAG_ROUNDED_POLYGON = 2`, 6 words/vertex).
Uint8List _encodeRoundedPolygon(List<(double xPct, double xPx, double yPct, double yPx, double r, double s)> verts) {
  final out = Uint8List((2 + verts.length * 6) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, 2, Endian.little)
    ..setUint32(4, verts.length, Endian.little);
  for (var i = 0; i < verts.length; i++) {
    final (xp, xpx, yp, ypx, r, s) = verts[i];
    final b = (2 + i * 6) * 4;
    d
      ..setFloat32(b, xp, Endian.little)
      ..setFloat32(b + 4, xpx, Endian.little)
      ..setFloat32(b + 8, yp, Endian.little)
      ..setFloat32(b + 12, ypx, Endian.little)
      ..setFloat32(b + 16, r, Endian.little)
      ..setFloat32(b + 20, s, Endian.little);
  }
  return out;
}

/// Canonical 180° check-badge cutout card matching `packages/core/tables/tests/suite/box_shape.rs`.
/// `check = 24`, `gap = 4`, `r = 16`, `c = r * sqrt(2) ≈ 22.6274`.
Uint8List _encodeCheckBadgeCutoutCard({double radius = 16.0}) {
  final c = radius * math.sqrt2;
  return _encodeRoundedPolygon(<(double, double, double, double, double, double)>[
    (0.0, 0.0, 0.0, c, radius, 0.0),
    (0.0, c, 0.0, 2.0 * c, radius, 0.0),
    (0.0, 2.0 * c, 0.0, c, radius, 0.0),
    (0.0, c, 0.0, 0.0, radius, 0.0),
    (1.0, 0.0, 0.0, 0.0, radius, 0.0),
    (1.0, 0.0, 1.0, 0.0, radius, 0.0),
    (0.0, 0.0, 1.0, 0.0, radius, 0.0),
  ]);
}

/// High-vertex star polygon (> 128 verbs) to exercise scratch-buffer growth on truncation.
Uint8List _encodeManyPointStar(int points) {
  final verts = <(double, double, double, double, double, double)>[];
  final total = points * 2;
  for (var i = 0; i < total; i++) {
    final a = (i * 2.0 * math.pi) / total;
    final rad = i.isEven ? 0.48 : 0.28;
    verts.add((0.5 + rad * math.cos(a), 0.0, 0.5 + rad * math.sin(a), 0.0, 2.0, 0.0));
  }
  return _encodeRoundedPolygon(verts);
}

void _fill(SceneBuilder b, int node, int color) => b.bits(visualShape, node, VisualTable.background, color);

Future<Uint8List> _paint(
  SceneBuilder b,
  NvBoxShapeResolver resolver, {
  int width = 160,
  int height = 120,
  Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{},
}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(
    width,
    height,
    (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res, boxShapes: resolver),
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  late RuntimeApi api;
  late BoxShapeFfiResolver resolver;

  setUpAll(() {
    api = RuntimeApi.open(runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'));
    resolver = BoxShapeFfiResolver(api);
  });

  tearDownAll(() {
    resolver.dispose();
    resolver.dispose(); // idempotent
  });

  group('Visual::border_shape via single-source libnv_runtime C ABI', () {
    test('path building handles MoveTo/LineTo/CubicTo/Close, truncation growth, None, and malformed input', () {
      final cutout = _encodeCheckBadgeCutoutCard();
      var moves = 0, lines = 0, cubics = 0, closes = 0;
      final ok = resolver.resolve(
        cutout, 0, 0, 160, 120, 0,
        moveTo: (_, __) => moves++,
        lineTo: (_, __) => lines++,
        cubicTo: (_, __, ___, ____, _____, ______) => cubics++,
        close: () => closes++,
      );
      expect(ok, isTrue);
      expect(moves, 1);
      expect(cubics, greaterThanOrEqualTo(7), reason: 'rounded 7-vertex cutout emits curved arcs');
      expect(closes, 1);

      final path = nvBoxShapePath(resolver, cutout, const Rect.fromLTWH(0, 0, 160, 120));
      expect(path, isNotNull);
      expect(path!.getBounds().width, closeTo(160, 1.0));
      expect(path.getBounds().height, closeTo(120, 1.0));

      // Complex 40-point star (> 128 verbs) triggers truncation retry and grows scratch cleanly.
      final star = _encodeManyPointStar(40);
      var starVerbs = 0;
      final starOk = resolver.resolve(
        star, 0, 0, 200, 200, 0,
        moveTo: (_, __) => starVerbs++,
        lineTo: (_, __) => starVerbs++,
        cubicTo: (_, __, ___, ____, _____, ______) => starVerbs++,
        close: () => starVerbs++,
      );
      expect(starOk, isTrue);
      expect(starVerbs, greaterThan(128));

      // BoxShape::None and malformed payloads return null/false.
      expect(nvBoxShapePath(resolver, _encodeBoxShapeNone(), const Rect.fromLTWH(0, 0, 100, 100)), isNull);
      expect(nvBoxShapePath(resolver, Uint8List.fromList([99, 0, 0, 0]), const Rect.fromLTWH(0, 0, 100, 100)), isNull);
      expect(resolver.containsPoint(Uint8List.fromList([1, 2, 3]), 10, 10, 100, 100), isFalse);
    });

    test('180-degree check-badge cutout renders accurately and gates deepestAt hit-testing', () async {
      const r = 16.0;
      final c = r * math.sqrt2; // ≈ 22.63
      final cutout = _encodeCheckBadgeCutoutCard(radius: r);

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 120));
      // A green check-badge sitting in the top-left cutout cavity behind/sibling to the card.
      final badge = b.node(const Rect.fromLTWH(10, 10, 24, 24), parent: root);
      final card = b.node(const Rect.fromLTWH(0, 0, 160, 120), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, badge, packRgba(0, 255, 0));
      _fill(b, card, packRgba(0, 0, 255));
      b.bits(visualShape, card, VisualTable.borderShape, 10);

      final payloads = <int, (Key64, Uint8List)>{
        10: (VisualTable.borderShapeResourceKind, cutout),
      };
      final px = await _paint(b, resolver, payloads: payloads);

      // Inside the 180° cutout cavity: green badge shines through!
      expect(pixelAt(px, 160, 22, 22), _green, reason: 'badge inside 180° cutout is visible');
      // Very top-left corner outside badge and outside card: white root.
      expect(pixelAt(px, 160, 2, 2), _white, reason: 'top-left corner is cut out');
      // Card body past the 180° arc is blue.
      expect(pixelAt(px, 160, 80, 60), _blue, reason: 'card center is filled');
      expect(pixelAt(px, 160, (c + r + 3).round(), c.round()), _blue, reason: 'right of 180° hug arc is filled');
      expect(pixelAt(px, 160, c.round(), (c + r + 3).round()), _blue, reason: 'below 180° hug arc is filled');
      // Rounded bottom-right corner outside arc is white.
      expect(pixelAt(px, 160, 159, 119), _white, reason: 'bottom-right corner is rounded');

      // Hit-testing via NvSceneTree.deepestAt:
      final res = InMemorySceneResources(payloads);
      final tree = NvSceneTree(b.build(), resources: res, boxShapes: resolver);
      final cardIdx = tree.s.indexOf(card);
      final badgeIdx = tree.s.indexOf(badge);
      final rootIdx = tree.s.indexOf(root);

      expect(tree.deepestAt(Offset(c, c), (_) => true), badgeIdx,
          reason: 'tap in 180° cutout falls through card to green badge');
      expect(tree.deepestAt(const Offset(2, 2), (_) => true), rootIdx,
          reason: 'tap at (2, 2) misses both card and badge and hits root');
      expect(tree.deepestAt(Offset(c + r * 0.65, c + r * 0.65), (_) => true), badgeIdx,
          reason: 'tap inside circular cutout cavity over badge misses card and hits badge');
      expect(tree.deepestAt(Offset(c + r * 0.85, c), (_) => true), rootIdx,
          reason: 'tap in 4px gap between badge and cutout rim misses both card and badge');
      final diag = (r + 2.0) / math.sqrt2;
      expect(tree.deepestAt(Offset(c + diag, c + diag), (_) => true), cardIdx,
          reason: 'tap just outside 180° hug arc hits card');
      expect(tree.deepestAt(const Offset(120, 80), (_) => true), cardIdx,
          reason: 'tap in card body hits card');
      expect(tree.deepestAt(const Offset(159, 119), (_) => true), rootIdx,
          reason: 'tap outside rounded bottom-right corner misses card');
    });

    test('concave inner border paints cleanly inside outerPath without bleeding into cutout', () async {
      const r = 16.0;
      final c = r * math.sqrt2;
      final cutout = _encodeCheckBadgeCutoutCard(radius: r);

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 120));
      final card = b.node(const Rect.fromLTWH(0, 0, 160, 120), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, card, packRgba(0, 0, 255));
      b
        ..bits(visualShape, card, VisualTable.borderShape, 11)
        ..bits(visualShape, card, VisualTable.borderColor, packRgba(255, 0, 0))
        ..f32(visualShape, card, VisualTable.borderWidth, 6.0);

      final payloads = <int, (Key64, Uint8List)>{
        11: (VisualTable.borderShapeResourceKind, cutout),
      };
      final px = await _paint(b, resolver, payloads: payloads);

      // Inside cutout cavity: must remain pure white (no outer stroke bleed!).
      expect(pixelAt(px, 160, 22, 22), _white, reason: 'cutout cavity stays white with zero outer bleed');
      final innerCavity = (c + (r - 3.0) / math.sqrt2).round();
      expect(pixelAt(px, 160, innerCavity, innerCavity), _white, reason: 'just inside cutout cavity stays white');

      // Right along the concave inner rim (3px inside the 6px border): red border!
      final rimX = (c + (r + 3.0) / math.sqrt2).round();
      expect(pixelAt(px, 160, rimX, rimX), _red, reason: 'concave cutout rim paints red inner border');
      // Straight top edge (y = 2, x = 100): red border.
      expect(pixelAt(px, 160, 100, 2), _red, reason: 'top straight edge paints red inner border');
      // Interior past border (x = 100, y = 40): blue fill.
      expect(pixelAt(px, 160, 100, 40), _blue, reason: 'card interior stays blue fill');
    });

    test('outer shadow, gradient fill, inset shadow, inner child clip, and concentric outline paint cleanly', () async {
      final cutout = _encodeCheckBadgeCutoutCard(radius: 16.0);
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 140));
      final card = b.node(const Rect.fromLTWH(20, 20, 120, 90), parent: root);
      // Child fills entire card rect — overflow:clip must clip it to innerPath (inset by borderWidth = 6).
      final child = b.node(const Rect.fromLTWH(20, 20, 120, 90), parent: card);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, child, packRgba(0, 255, 0));
      b
        ..bits(visualShape, card, VisualTable.borderShape, 20)
        ..bits(visualShape, card, VisualTable.backgroundFill, 21)
        ..bits(visualShape, card, VisualTable.boxShadows, 22)
        ..bits(visualShape, card, VisualTable.borderColor, packRgba(255, 0, 0))
        ..f32(visualShape, card, VisualTable.borderWidth, 6.0)
        ..bits(visualShape, card, VisualTable.overflowX, NvOverflow.clip)
        ..bits(visualShape, card, VisualTable.overflowY, NvOverflow.clip)
        ..bits(visualShape, card, VisualTable.outlineColor, packRgba(0, 0, 255))
        ..f32(visualShape, card, VisualTable.outlineWidth, 2.0)
        ..f32(visualShape, card, VisualTable.outlineOffset, 4.0);

      final payloads = <int, (Key64, Uint8List)>{
        20: (VisualTable.borderShapeResourceKind, cutout),
        21: (
          VisualTable.backgroundFillResourceKind,
          encodeLinearBackgroundFill(90, [(0.0, packRgba(255, 200, 0)), (1.0, packRgba(200, 0, 255))]),
        ),
        22: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows([
            NvBoxShadow(offsetX: 0, offsetY: 8, blurRadius: 6, spreadRadius: 0, color: packRgba(0, 0, 0, 180)),
            NvBoxShadow(offsetX: 0, offsetY: 2, blurRadius: 4, spreadRadius: 0, color: packRgba(0, 0, 0, 120), inset: true),
          ]),
        ),
      };
      final px = await _paint(b, resolver, width: 160, height: 140, payloads: payloads);

      // Child is clipped inside innerPath: top border band at y=22 (2px into 6px border) stays red, NOT overwritten by green child!
      expect(pixelAt(px, 160, 90, 22), _red, reason: 'child clipped to innerPath does not paint over red border');
      // Child interior paints green.
      expect(pixelAt(px, 160, 90, 65), _green, reason: 'child interior paints inside innerPath');
      // Outward focus outline at offset=4, width=2 -> centerline 5px above top edge (y = 20 - 5 = 15) is blue!
      final (or, og, ob, _) = pixelAt(px, 160, 90, 15);
      expect(ob, greaterThan(200), reason: 'focus outline above top edge is blue ($or,$og,$ob)');
      expect(or, lessThan(40), reason: 'focus outline above top edge has low red ($or,$og,$ob)');
      // Outer drop shadow below bottom edge (y = 110 + 8 = 118, x = 80) darkens white background.
      final (sr, sg, sb, _) = pixelAt(px, 160, 80, 118);
      expect(sr, lessThan(240), reason: 'outer drop shadow darkens pixels below card ($sr,$sg,$sb)');
      expect(sg, lessThan(240));

      // Verify composited paintWithContext pushes ClipPathLayer cleanly.
      final rootLayer = OffsetLayer();
      final pc = _TestPaintingContext(rootLayer, const Rect.fromLTWH(0, 0, 160, 140));
      final res = InMemorySceneResources(payloads);
      NvScenePainter().paintWithContext(
        pc,
        NvSceneTree(b.build(), resources: res, boxShapes: resolver),
        Offset.zero,
        resources: res,
      );
      pc.finish();
      final sb2 = ui.SceneBuilder();
      rootLayer.addToScene(sb2);
      final built = sb2.build();
      built.dispose();
    });

    test('collapsed inner path (border >= min(w, h) / 2) hides clipped children and inset shadows', () async {
      // `BoxShape::Capsule`: the kernel emits no inner path once the inset reaches half the box.
      final capsule = Uint8List.fromList([3, 0, 0, 0]);
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 120));
      final card = b.node(const Rect.fromLTWH(20, 20, 120, 60), parent: root);
      final child = b.node(const Rect.fromLTWH(20, 20, 120, 60), parent: card);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, child, packRgba(0, 255, 0));
      b
        ..bits(visualShape, card, VisualTable.borderShape, 30)
        ..bits(visualShape, card, VisualTable.boxShadows, 31)
        // Translucent border: anything painted below it (child, inset shadow) would show through.
        ..bits(visualShape, card, VisualTable.borderColor, packRgba(0, 0, 255, 64))
        ..f32(visualShape, card, VisualTable.borderWidth, 30.0)
        ..bits(visualShape, card, VisualTable.overflowX, NvOverflow.clip)
        ..bits(visualShape, card, VisualTable.overflowY, NvOverflow.clip);
      final payloads = <int, (Key64, Uint8List)>{
        30: (VisualTable.borderShapeResourceKind, capsule),
        31: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows([
            NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 0, spreadRadius: 0, color: packRgba(255, 0, 0), inset: true),
          ]),
        ),
      };
      expect(resolver.resolve(capsule, 0, 0, 120, 60, 30,
          moveTo: (_, __) {}, lineTo: (_, __) {}, cubicTo: (_, __, ___, ____, _____, ______) {}, close: () {}),
          isFalse, reason: 'the kernel collapses a 30px inset of a 60px-high box');
      final px = await _paint(b, resolver, payloads: payloads);
      for (var y = 20; y < 80; y += 2) {
        for (var x = 20; x < 140; x += 2) {
          final (r, g, _, _) = pixelAt(px, 160, x, y);
          expect(g > 200 && r < 100, isFalse, reason: 'no green child pixel at ($x, $y)');
          expect(r > 200 && g < 100, isFalse, reason: 'no red inset-shadow pixel at ($x, $y)');
        }
      }
      // Border still paints (translucent blue over white) in the capsule body.
      final (r, g, bl, _) = pixelAt(px, 160, 80, 50);
      expect(bl, 255);
      expect(r, lessThan(255));
      expect(g, lessThan(255));
    });

    test('NvBoxShapePaths caches by content, evicts least recently used, and resets per resolver', () {
      final cache = NvBoxShapePaths(capacity: 2);
      final a = _encodeCheckBadgeCutoutCard();
      const rect = Rect.fromLTWH(0, 0, 160, 120);
      final p1 = cache.resolve(resolver, a, rect);
      expect(p1, isNotNull);
      expect(identical(cache.resolve(resolver, Uint8List.fromList(a), rect), p1), isTrue,
          reason: 'equal content from a fresh payload view hits');
      a[a.length - 1] ^= 0x01; // mutating the caller's bytes never corrupts the cached key
      expect(identical(cache.resolve(resolver, _encodeCheckBadgeCutoutCard(), rect), p1), isTrue);
      expect(cache.resolve(resolver, Uint8List.fromList([3, 0, 0, 0]), rect, insetPx: 60), isNull,
          reason: 'collapsed capsule inset caches null');
      final p2 = cache.resolve(resolver, _encodeCheckBadgeCutoutCard(), const Rect.fromLTWH(0, 0, 80, 60));
      expect(cache.length, 2);
      expect(identical(cache.resolve(resolver, _encodeCheckBadgeCutoutCard(), const Rect.fromLTWH(0, 0, 80, 60)), p2), isTrue);
      expect(identical(cache.resolve(resolver, _encodeCheckBadgeCutoutCard(), rect), p1), isFalse,
          reason: 'evicted entry resolves anew');
      expect(cache.resolve(null, _encodeCheckBadgeCutoutCard(), rect), isNull);
    });
  });
}
