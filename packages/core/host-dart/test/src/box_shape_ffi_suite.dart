/// Native FFI suite for `BoxShapeFfiResolver` (`nv_box_shape_resolve` / `nv_box_shape_contains_point`).
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

Uint8List _encodeRoundedPolygon(List<(double, double, double, double, double, double)> verts) {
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

void runBoxShapeFfi(Check c, RuntimeApi api, RuntimeSession session) {
  final resolver = session.boxShapes;
  const r = 16.0;
  final cut = r * math.sqrt2;
  final card = _encodeRoundedPolygon(<(double, double, double, double, double, double)>[
    (0, 0, 0, cut, r, 0),
    (0, cut, 0, 2 * cut, r, 0),
    (0, 2 * cut, 0, cut, r, 0),
    (0, cut, 0, 0, r, 0),
    (1, 0, 0, 0, r, 0),
    (1, 0, 1, 0, r, 0),
    (0, 0, 1, 0, r, 0),
  ]);

  var moves = 0, cubics = 0, closes = 0;
  final ok = resolver.resolve(
    card, 0, 0, 200, 120, 0,
    moveTo: (_, __) => moves++,
    lineTo: (_, __) {},
    cubicTo: (_, __, ___, ____, _____, ______) => cubics++,
    close: () => closes++,
  );
  c.that(ok, 'box_shape resolve succeeds');
  c.eq(moves, 1, 'box_shape emits 1 MoveTo');
  c.that(cubics >= 7, 'box_shape emits >= 7 cubics');
  c.eq(closes, 1, 'box_shape emits Close');

  // Hit-testing parity with Rust 180° cutout.
  c.that(!resolver.containsPoint(card, cut, cut, 200, 120), 'cutout center misses');
  c.that(!resolver.containsPoint(card, 2, 2, 200, 120), 'top-left corner misses');

  // `Visual::clip_path` shapes are `nv.res.box_shape` payloads hit-tested by the same kernel.
  final circle = encodeBoxShapeCircle(0.5, 0.5, 0.5);
  c.that(resolver.containsPoint(circle, 50, 50, 100, 100), 'clip circle contains center');
  c.that(resolver.containsPoint(circle, 99, 50, 100, 100), 'clip circle reaches the edge midpoint');
  c.that(!resolver.containsPoint(circle, 5, 5, 100, 100), 'clip circle excludes the corner');
  final inset = encodeBoxShapeInset(10, 20, 10, 20, 12);
  c.that(resolver.containsPoint(inset, 50, 50, 100, 100), 'clip inset contains center');
  c.that(!resolver.containsPoint(inset, 10, 50, 100, 100), 'clip inset excludes the left inset');
  c.that(!resolver.containsPoint(inset, 21, 11, 100, 100), 'clip inset excludes the rounded corner');
  final clipStar = encodeBoxShapePolygon([(0.5, 0.0), (0.8, 1.0), (0.0, 0.38), (1.0, 0.38), (0.2, 1.0)]);
  c.that(!resolver.containsPoint(clipStar, 50, 52, 100, 100), 'even-odd star excludes center hole');
  c.that(resolver.containsPoint(clipStar, 50, 20, 100, 100), 'even-odd star includes top tip');
  c.that(resolver.containsPoint(card, 120, 60, 200, 120), 'card body hits');
  c.that(!resolver.containsPoint(card, 199, 119, 200, 120), 'rounded bottom-right corner misses');

  // Truncation retry / scratch growth (> 128 verbs).
  final starVerts = <(double, double, double, double, double, double)>[];
  for (var i = 0; i < 80; i++) {
    final a = (i * 2.0 * math.pi) / 80;
    final rad = i.isEven ? 0.48 : 0.28;
    starVerts.add((0.5 + rad * math.cos(a), 0, 0.5 + rad * math.sin(a), 0, 2, 0));
  }
  final star = _encodeRoundedPolygon(starVerts);
  var starVerbs = 0;
  c.that(
    resolver.resolve(
      star, 0, 0, 200, 200, 0,
      moveTo: (_, __) => starVerbs++,
      lineTo: (_, __) => starVerbs++,
      cubicTo: (_, __, ___, ____, _____, ______) => starVerbs++,
      close: () => starVerbs++,
    ),
    'complex star resolves via scratch growth',
  );
  c.that(starVerbs > 128, 'complex star emitted > 128 verbs ($starVerbs)');

  // Malformed and BoxShape::None rejection.
  final noneBytes = Uint8List(4);
  c.that(!nvBoxShapeBytesActive(noneBytes), 'BoxShape::None is inactive');
  c.that(!resolver.containsPoint(noneBytes, 50, 50, 100, 100), 'None containsPoint false');
  c.that(!resolver.containsPoint(Uint8List.fromList([99, 0, 0, 0]), 50, 50, 100, 100), 'invalid tag false');

  // Standalone resolver dispose idempotence.
  final standalone = BoxShapeFfiResolver(api);
  c.that(standalone.containsPoint(card, 120, 60, 200, 120), 'standalone hits');
  standalone.dispose();
  standalone.dispose();
  c.that(standalone.isDisposed, 'standalone marked disposed');
  c.that(!standalone.containsPoint(card, 120, 60, 200, 120), 'disposed resolver returns false');

  // Single-source `nvEmitContinuousRRect` & `nvResolveContinuousRRect` via `nv_box_shape_resolve`:
  // matches Rust `squircle.rs` golden coordinates within 1e-4 (also via auto-registered default resolver).
  var sqMoves = 0, sqLines = 0, sqCubics = 0, sqCloses = 0;
  late (double, double) sqMovePt, sqLinePt;
  final sqCubicPts = <(double, double, double, double, double, double)>[];
  nvEmitContinuousRRect(
    10, 20, 200, 120, 20,
    moveTo: (x, y) { sqMoves++; sqMovePt = (x, y); },
    lineTo: (x, y) { if (sqLines == 0) sqLinePt = (x, y); sqLines++; },
    cubicTo: (c1x, c1y, c2x, c2y, x, y) {
      sqCubics++;
      sqCubicPts.add((c1x, c1y, c2x, c2y, x, y));
    },
    close: () => sqCloses++,
  );
  c.eq((sqMoves, sqLines, sqCubics, sqCloses), (1, 4, 12, 1), 'FFI continuous rrect emits 12 cubics');
  c.closeTo(sqMovePt.$1, 40.57330, 1e-4, 'FFI squircle movePt.x');
  c.closeTo(sqMovePt.$2, 20.0, 1e-4, 'FFI squircle movePt.y');
  c.closeTo(sqLinePt.$1, 179.42670, 1e-4, 'FFI squircle linePt.x');
  c.closeTo(sqCubicPts[0].$1, 190.99283, 1e-4, 'FFI squircle cubic[0].c1x');
  c.closeTo(sqCubicPts[0].$3, 194.80157, 1e-4, 'FFI squircle cubic[0].c2x');
  c.closeTo(sqCubicPts[0].$5, 199.07981, 1e-4, 'FFI squircle cubic[0].x');
  c.closeTo(sqCubicPts[0].$6, 22.17987, 1e-4, 'FFI squircle cubic[0].y');
  c.closeTo(sqCubicPts[1].$1, 202.84305, 1e-4, 'FFI squircle cubic[1].c1x');
  c.closeTo(sqCubicPts[1].$2, 24.09734, 1e-4, 'FFI squircle cubic[1].c1y');
  c.closeTo(sqCubicPts[1].$5, 207.82013, 1e-4, 'FFI squircle cubic[1].x');
  c.closeTo(sqCubicPts[1].$6, 30.92019, 1e-4, 'FFI squircle cubic[1].y');
  c.closeTo(sqCubicPts[2].$2, 35.19842, 1e-4, 'FFI squircle cubic[2].c1y');
  c.closeTo(sqCubicPts[2].$4, 39.00717, 1e-4, 'FFI squircle cubic[2].c2y');
  c.closeTo(sqCubicPts[2].$6, 50.57330, 1e-4, 'FFI squircle cubic[2].y');

  // Pill clamping collapses to 4 circular corner cubics; containsPoint delegates to kernel.
  var pillCubics = 0;
  c.that(
    nvResolveContinuousRRect(
      resolver, 0, 0, 200, 120, 60,
      moveTo: (_, __) {},
      lineTo: (_, __) {},
      cubicTo: (_, __, ___, ____, _____, ______) => pillCubics++,
      close: () {},
    ),
    'pill clamping resolves',
  );
  c.eq(pillCubics, 4, 'pill clamping emits 4 circular cubics');
  c.that(nvContinuousRRectContainsPoint(resolver, 10, 20, 200, 120, 20, 110, 80), 'continuous rrect center hits');
  c.that(!nvContinuousRRectContainsPoint(resolver, 10, 20, 200, 120, 20, 11, 21), 'continuous rrect corner misses');

  // P1 #8: Huge radius clamps cleanly in FFI (`double.maxFinite`, `double.infinity`).
  for (final huge in <double>[double.maxFinite, double.infinity]) {
    var hugeCubics = 0;
    c.that(
      nvResolveContinuousRRect(
        resolver, 0, 0, 200, 120, huge,
        moveTo: (_, __) {}, lineTo: (_, __) {},
        cubicTo: (_, __, ___, ____, _____, ______) => hugeCubics++,
        close: () {},
      ),
      'huge radius $huge resolves',
    );
    c.eq(hugeCubics, 4, 'huge radius $huge clamps to capsule');
    c.that(nvContinuousRRectContainsPoint(resolver, 0, 0, 200, 120, huge, 100, 60), 'huge radius center hits');
    c.that(!nvContinuousRRectContainsPoint(resolver, 0, 0, 200, 120, huge, 2, 2), 'huge radius corner misses');
  }

  // P1 #8: Re-entrant `resolver.resolve` inside a callback does not corrupt outer scratch buffers.
  var outerCubics = 0;
  var innerCubics = 0;
  final reOk = nvResolveContinuousRRect(
    resolver, 10, 20, 200, 120, 20,
    moveTo: (_, __) {
      nvResolveContinuousRRect(
        resolver, 0, 0, 200, 120, 60,
        moveTo: (_, __) {}, lineTo: (_, __) {},
        cubicTo: (_, __, ___, ____, _____, ______) => innerCubics++,
        close: () {},
      );
    },
    lineTo: (_, __) {},
    cubicTo: (_, __, ___, ____, _____, ______) => outerCubics++,
    close: () {},
  );
  c.that(reOk, 're-entrant FFI resolve succeeds');
  c.eq(innerCubics, 4, 'inner re-entrant resolve emitted 4 pill cubics');
  c.eq(outerCubics, 12, 'outer resolve still emitted all 12 squircle cubics uncorrupted');

  // P1 #8: Single-sourced `NvResolvedBoxBorders.rrectPerimeter` matches G2 squircle contour.
  final contP = NvResolvedBoxBorders.rrectPerimeter(120, 80, 16, continuous: true, resolver: resolver);
  final circP = NvResolvedBoxBorders.rrectPerimeter(120, 80, 16, continuous: false);
  c.that(contP > circP - 5.0 && contP < 400.0 && (contP - circP).abs() > 0.05,
      'FFI rrectPerimeter uses single-sourced G2 squircle contour ($contP vs $circP)');

  // P1 #8: Multi-session default resolver stack promotes next live resolver when earlier one disposes.
  final savedDefault = nvDefaultBoxShapeResolver;
  nvSetDefaultBoxShapeResolver(null);
  final s1 = BoxShapeFfiResolver(api);
  final s2 = BoxShapeFfiResolver(api);
  c.that(identical(nvDefaultBoxShapeResolver, s1), 'first live resolver becomes default');
  s1.dispose();
  c.that(identical(nvDefaultBoxShapeResolver, s2), 'disposing s1 promotes s2 to default');
  var promoCubics = 0;
  nvEmitContinuousRRect(
    10, 20, 200, 120, 20,
    moveTo: (_, __) {}, lineTo: (_, __) {},
    cubicTo: (_, __, ___, ____, _____, ______) => promoCubics++,
    close: () {},
  );
  c.eq(promoCubics, 12, 'promoted default resolver emits 12 squircle cubics');
  s2.dispose();
  nvSetDefaultBoxShapeResolver(savedDefault);
}
