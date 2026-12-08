import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

void main() {
  test('NvClipShapeView round-trips every variant and rejects malformed bytes', () {
    final inset = NvClipShapeView.tryDecode(encodeClipShapeInset(0.1, 0.2, 0.15, 0.05, 8.0));
    expect(inset?.kind, NvClipShapeKind.inset);
    expect(inset?.radius, closeTo(8.0, 1e-4));

    final circle = NvClipShapeView.tryDecode(encodeClipShapeCircle(0.5, 0.5, 0.4));
    expect(circle?.kind, NvClipShapeKind.circle);
    expect(NvClipShapeView.resolveCircleRadiusPx(0.5, 100, 100), closeTo(50.0, 0.01));

    final ellipse = NvClipShapeView.tryDecode(encodeClipShapeEllipse(0.5, 0.5, 0.45, 0.25));
    expect(ellipse?.kind, NvClipShapeKind.ellipse);

    final poly = NvClipShapeView.tryDecode(encodeClipShapePolygon([(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]));
    expect(poly?.kind, NvClipShapeKind.polygon);
    expect(poly?.pointCount, 3);
    expect(poly?.pointX(0), closeTo(0.5, 1e-5));

    expect(NvClipShapeView.tryDecode(Uint8List.fromList([1, 2, 3])), isNull);
    expect(NvClipShapeView.tryDecode(encodeClipShapeCircle(0.5, 0.5, -1.0)), isNull);
  });

  test('nvComputeFadingEdgeExtents & nvFadingEdgeMaskStops match Rust', () {
    final (s0, e0) = nvComputeFadingEdgeExtents(0, 500, 200, 40);
    expect(s0, 0.0);
    expect(e0, closeTo(40.0, 1e-4));
    final st0 = nvFadingEdgeMaskStops(s0, e0, 200);
    expect(st0?.alphas, [1.0, 1.0, 1.0, 0.0]);

    final (sm, em) = nvComputeFadingEdgeExtents(100, 500, 200, 40);
    final stm = nvFadingEdgeMaskStops(sm, em, 200);
    expect(stm?.alphas, [0.0, 1.0, 1.0, 0.0]);
  });

  test('nvEmitContinuousRRect matches Rust squircle.rs golden coordinates within 1e-4', () {
    var moves = 0, lines = 0, cubics = 0, closes = 0;
    late (double, double) movePt, linePt;
    final cubicPts = <(double, double, double, double, double, double)>[];
    nvEmitContinuousRRect(
      10, 20, 200, 120, 20,
      moveTo: (x, y) { moves++; movePt = (x, y); },
      lineTo: (x, y) { if (lines == 0) linePt = (x, y); lines++; },
      cubicTo: (c1x, c1y, c2x, c2y, x, y) { cubics++; cubicPts.add((c1x, c1y, c2x, c2y, x, y)); },
      close: () => closes++,
    );
    expect((moves, lines, cubics, closes), (1, 4, 12, 1));
    expect(movePt.$1, closeTo(40.57330, 1e-4));
    expect(movePt.$2, closeTo(20.0, 1e-4));
    expect(linePt.$1, closeTo(179.42670, 1e-4));
    expect(cubicPts[0].$1, closeTo(190.99283, 1e-4));
    expect(cubicPts[0].$3, closeTo(194.80157, 1e-4));
    expect(cubicPts[0].$5, closeTo(199.07981, 1e-4));
    expect(cubicPts[0].$6, closeTo(22.17987, 1e-4));
    expect(cubicPts[1].$1, closeTo(202.84305, 1e-4));
    expect(cubicPts[1].$2, closeTo(24.09734, 1e-4));
    expect(cubicPts[1].$5, closeTo(207.82013, 1e-4));
    expect(cubicPts[1].$6, closeTo(30.92019, 1e-4));
    expect(cubicPts[2].$2, closeTo(35.19842, 1e-4));
    expect(cubicPts[2].$4, closeTo(39.00717, 1e-4));
    expect(cubicPts[2].$6, closeTo(50.57330, 1e-4));
  });

  test('resolveInsetRect, containsPoint (EvenOdd star + inset), and nvResolveScrollFadingStops', () {
    final inset = NvClipShapeView.tryDecode(encodeClipShapeInset(10, 20, 10, 20, 12))!;
    final ir = inset.resolveInsetRect(100, 100);
    expect(ir, (x: 20.0, y: 10.0, w: 60.0, h: 80.0, radius: 12.0));
    expect(inset.resolveInsetRect(30, 100), isNull);
    expect(nvClipShapeContainsPoint(inset, 50, 50, 100, 100), isTrue);
    expect(nvClipShapeContainsPoint(inset, 21, 11, 100, 100), isFalse);

    final star = NvClipShapeView.tryDecode(
      encodeClipShapePolygon([(0.5, 0.0), (0.8, 1.0), (0.0, 0.38), (1.0, 0.38), (0.2, 1.0)]),
    )!;
    expect(star.containsPoint(50, 52, 100, 100), isFalse);
    expect(star.containsPoint(50, 20, 100, 100), isTrue);

    final both = nvResolveScrollFadingStops(
      scrollX: 100, scrollY: 0, contentW: 500, contentH: 500,
      viewportW: 200, viewportH: 200, fadingEdgeLength: 40, allowX: true, allowY: true,
    );
    expect(both.x?.alphas, [0.0, 1.0, 1.0, 0.0]);
    expect(both.y?.alphas, [1.0, 1.0, 1.0, 0.0]);
  });

  test('nvPagingSnapAxis & nvPagingSnapTarget match C++/Swift/Java', () {
    expect(nvPagingSnapAxis(140, 200, 600), closeTo(200.0, 1e-4));
    expect(nvPagingSnapAxis(90, 200, 600), closeTo(0.0, 1e-4));
    expect(nvPagingSnapAxis(360, 200, 500), closeTo(300.0, 1e-4));
    expect(nvPagingSnapAxis(50, 200, 200), closeTo(0.0, 1e-4));
    expect(nvPagingSnapAxis(double.nan, 200, 600), closeTo(0.0, 1e-4));

    expect(
      nvPagingSnapTarget(
        axes: NvScrollAxes.vertical, x: 45, y: 140,
        viewportW: 100, viewportH: 200, contentW: 400, contentH: 600,
      ),
      (x: 45.0, y: 200.0),
    );
    expect(
      nvPagingSnapTarget(
        axes: NvScrollAxes.horizontal, x: 160, y: 45,
        viewportW: 200, viewportH: 100, contentW: 600, contentH: 400,
      ),
      (x: 200.0, y: 45.0),
    );
    expect(
      nvPagingSnapTarget(
        axes: NvScrollAxes.both, x: 160, y: 290,
        viewportW: 200, viewportH: 200, contentW: 600, contentH: 600,
      ),
      (x: 200.0, y: 200.0),
    );
  });
}
