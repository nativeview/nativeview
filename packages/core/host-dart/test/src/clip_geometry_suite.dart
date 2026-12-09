import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runClipGeometry(Check c) {
  // NvClipShapeView round-trips every variant and rejects malformed bytes.
  final inset = NvClipShapeView.tryDecode(encodeClipShapeInset(0.1, 0.2, 0.15, 0.05, 8.0));
  c.eq(inset?.kind, NvClipShapeKind.inset, 'inset kind');
  c.closeTo(inset?.radius, 8.0, 1e-4, 'inset radius');

  final circle = NvClipShapeView.tryDecode(encodeClipShapeCircle(0.5, 0.5, 0.4));
  c.eq(circle?.kind, NvClipShapeKind.circle, 'circle kind');
  c.closeTo(NvClipShapeView.resolveCircleRadiusPx(0.5, 100, 100), 50.0, 0.01, 'circle radius px');

  final ellipse = NvClipShapeView.tryDecode(encodeClipShapeEllipse(0.5, 0.5, 0.45, 0.25));
  c.eq(ellipse?.kind, NvClipShapeKind.ellipse, 'ellipse kind');

  final poly = NvClipShapeView.tryDecode(encodeClipShapePolygon([(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]));
  c.eq(poly?.kind, NvClipShapeKind.polygon, 'polygon kind');
  c.eq(poly?.pointCount, 3, 'polygon pointCount');
  c.closeTo(poly?.pointX(0), 0.5, 1e-5, 'polygon pointX(0)');

  c.eq(NvClipShapeView.tryDecode(Uint8List.fromList([1, 2, 3])), null, 'malformed clip shape rejected');
  c.eq(NvClipShapeView.tryDecode(encodeClipShapeCircle(0.5, 0.5, -1.0)), null, 'negative radius circle rejected');

  // nvComputeFadingEdgeExtents & nvFadingEdgeMaskStops match Rust.
  final (s0, e0) = nvComputeFadingEdgeExtents(0, 500, 200, 40);
  c.eq(s0, 0.0, 'fading edge start at top');
  c.closeTo(e0, 40.0, 1e-4, 'fading edge end at top');
  final st0 = nvFadingEdgeMaskStops(s0, e0, 200);
  c.listEq(st0?.alphas, <double>[1.0, 1.0, 1.0, 0.0], 'fading edge alphas at top');

  final (sm, em) = nvComputeFadingEdgeExtents(100, 500, 200, 40);
  final stm = nvFadingEdgeMaskStops(sm, em, 200);
  c.listEq(stm?.alphas, <double>[0.0, 1.0, 1.0, 0.0], 'fading edge alphas in middle');

  // nvEmitContinuousRRect matches Rust squircle.rs golden coordinates within 1e-4.
  var moves = 0, lines = 0, cubics = 0, closes = 0;
  late (double, double) movePt, linePt;
  final cubicPts = <(double, double, double, double, double, double)>[];
  nvEmitContinuousRRect(
    10,
    20,
    200,
    120,
    20,
    moveTo: (x, y) {
      moves++;
      movePt = (x, y);
    },
    lineTo: (x, y) {
      if (lines == 0) {
        linePt = (x, y);
      }
      lines++;
    },
    cubicTo: (c1x, c1y, c2x, c2y, x, y) {
      cubics++;
      cubicPts.add((c1x, c1y, c2x, c2y, x, y));
    },
    close: () => closes++,
  );
  c.eq((moves, lines, cubics, closes), (1, 4, 12, 1), 'squircle command counts');
  c.closeTo(movePt.$1, 40.57330, 1e-4, 'squircle movePt.x');
  c.closeTo(movePt.$2, 20.0, 1e-4, 'squircle movePt.y');
  c.closeTo(linePt.$1, 179.42670, 1e-4, 'squircle linePt.x');
  c.closeTo(cubicPts[0].$1, 190.99283, 1e-4, 'squircle cubic[0].c1x');
  c.closeTo(cubicPts[0].$3, 194.80157, 1e-4, 'squircle cubic[0].c2x');
  c.closeTo(cubicPts[0].$5, 199.07981, 1e-4, 'squircle cubic[0].x');
  c.closeTo(cubicPts[0].$6, 22.17987, 1e-4, 'squircle cubic[0].y');
  c.closeTo(cubicPts[1].$1, 202.84305, 1e-4, 'squircle cubic[1].c1x');
  c.closeTo(cubicPts[1].$2, 24.09734, 1e-4, 'squircle cubic[1].c1y');
  c.closeTo(cubicPts[1].$5, 207.82013, 1e-4, 'squircle cubic[1].x');
  c.closeTo(cubicPts[1].$6, 30.92019, 1e-4, 'squircle cubic[1].y');
  c.closeTo(cubicPts[2].$2, 35.19842, 1e-4, 'squircle cubic[2].c1y');
  c.closeTo(cubicPts[2].$4, 39.00717, 1e-4, 'squircle cubic[2].c2y');
  c.closeTo(cubicPts[2].$6, 50.57330, 1e-4, 'squircle cubic[2].y');

  // resolveInsetRect, containsPoint (EvenOdd star + inset), and nvResolveScrollFadingStops.
  final insetPx = NvClipShapeView.tryDecode(encodeClipShapeInset(10, 20, 10, 20, 12))!;
  final ir = insetPx.resolveInsetRect(100, 100);
  c.eq(ir, (x: 20.0, y: 10.0, w: 60.0, h: 80.0, radius: 12.0), 'resolveInsetRect');
  c.eq(insetPx.resolveInsetRect(30, 100), null, 'collapsed resolveInsetRect is null');
  c.that(nvClipShapeContainsPoint(insetPx, 50, 50, 100, 100), 'inset contains center');
  c.that(!nvClipShapeContainsPoint(insetPx, 21, 11, 100, 100), 'inset excludes rounded corner');

  final star = NvClipShapeView.tryDecode(
    encodeClipShapePolygon([(0.5, 0.0), (0.8, 1.0), (0.0, 0.38), (1.0, 0.38), (0.2, 1.0)]),
  )!;
  c.that(!star.containsPoint(50, 52, 100, 100), 'even-odd star excludes center hole');
  c.that(star.containsPoint(50, 20, 100, 100), 'even-odd star includes top tip');

  final both = nvResolveScrollFadingStops(
    scrollX: 100,
    scrollY: 0,
    contentW: 500,
    contentH: 500,
    viewportW: 200,
    viewportH: 200,
    fadingEdgeLength: 40,
    allowX: true,
    allowY: true,
  );
  c.listEq(both.x?.alphas, <double>[0.0, 1.0, 1.0, 0.0], 'scroll fading stops x');
  c.listEq(both.y?.alphas, <double>[1.0, 1.0, 1.0, 0.0], 'scroll fading stops y');

  // nvPagingSnapAxis & nvPagingSnapTarget match C++/Swift/Java.
  c.closeTo(nvPagingSnapAxis(140, 200, 600), 200.0, 1e-4, 'paging snap forward');
  c.closeTo(nvPagingSnapAxis(90, 200, 600), 0.0, 1e-4, 'paging snap back');
  c.closeTo(nvPagingSnapAxis(360, 200, 500), 300.0, 1e-4, 'paging snap clamp max');
  c.closeTo(nvPagingSnapAxis(50, 200, 200), 0.0, 1e-4, 'paging snap non-overflow');
  c.closeTo(nvPagingSnapAxis(double.nan, 200, 600), 0.0, 1e-4, 'paging snap NaN');

  c.eq(
    nvPagingSnapTarget(
      axes: NvScrollAxes.vertical,
      x: 45,
      y: 140,
      viewportW: 100,
      viewportH: 200,
      contentW: 400,
      contentH: 600,
    ),
    (x: 45.0, y: 200.0),
    'paging snap target vertical',
  );
  c.eq(
    nvPagingSnapTarget(
      axes: NvScrollAxes.horizontal,
      x: 160,
      y: 45,
      viewportW: 200,
      viewportH: 100,
      contentW: 600,
      contentH: 400,
    ),
    (x: 200.0, y: 45.0),
    'paging snap target horizontal',
  );
  c.eq(
    nvPagingSnapTarget(
      axes: NvScrollAxes.both,
      x: 160,
      y: 290,
      viewportW: 200,
      viewportH: 200,
      contentW: 600,
      contentH: 600,
    ),
    (x: 200.0, y: 200.0),
    'paging snap target both',
  );
}
