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

  test('nvEmitContinuousRRect emits 12 cubics for non-degenerate squircle', () {
    var moves = 0, lines = 0, cubics = 0, closes = 0;
    nvEmitContinuousRRect(
      0, 0, 200, 120, 20,
      moveTo: (_, __) => moves++,
      lineTo: (_, __) => lines++,
      cubicTo: (_, __, ___, ____, _____, ______) => cubics++,
      close: () => closes++,
    );
    expect((moves, lines, cubics, closes), (1, 4, 12, 1));
  });
}
