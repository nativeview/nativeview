import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

final class _MockContinuousResolver implements NvBoxShapeResolver {
  int resolveCalls = 0;
  int containsCalls = 0;
  Uint8List? lastBytes;

  @override
  bool resolve(
    Uint8List shapeBytes,
    double x,
    double y,
    double width,
    double height,
    double insetPx, {
    required void Function(double x, double y) moveTo,
    required void Function(double x, double y) lineTo,
    required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
    required void Function() close,
  }) {
    resolveCalls++;
    lastBytes = Uint8List.fromList(shapeBytes);
    moveTo(x, y);
    lineTo(x + width, y);
    close();
    return true;
  }

  @override
  bool containsPoint(Uint8List shapeBytes, double px, double py, double width, double height) {
    containsCalls++;
    lastBytes = Uint8List.fromList(shapeBytes);
    return px >= 0.0 && py >= 0.0 && px <= width && py <= height;
  }
}

void runClipGeometry(Check c) {
  // nvComputeFadingEdgeExtents & nvFadingEdgeMaskStops match Rust.
  final (s0, e0) = nvComputeFadingEdgeExtents(0, 500, 200, 40);
  c.eq(s0, 0.0, 'fading edge start at top');
  c.closeTo(e0, 40.0, 1e-4, 'fading edge end at top');
  final st0 = nvFadingEdgeMaskStops(s0, e0, 200);
  c.listEq(st0?.alphas, <double>[1.0, 1.0, 1.0, 0.0], 'fading edge alphas at top');

  final (sm, em) = nvComputeFadingEdgeExtents(100, 500, 200, 40);
  final stm = nvFadingEdgeMaskStops(sm, em, 200);
  c.listEq(stm?.alphas, <double>[0.0, 1.0, 1.0, 0.0], 'fading edge alphas in middle');

  // encodeBoxShapeContinuousRRect emits canonical 68-byte BoxShape::Rect (4 Squircle corners).
  final sqBytes = encodeBoxShapeContinuousRRect(20.0);
  c.eq(sqBytes.length, nvBoxShapeRectByteLength, 'continuous rrect byte length');
  final sqView = ByteData.sublistView(sqBytes);
  c.eq(sqView.getUint32(0, Endian.little), 1, 'TAG_RECT = 1');
  for (var i = 0; i < 4; i++) {
    final base = (1 + i * 4) * 4;
    c.eq(sqView.getFloat32(base, Endian.little), 0.0, 'corner $i pct == 0');
    c.closeTo(sqView.getFloat32(base + 4, Endian.little), 20.0, 1e-5, 'corner $i px == 20');
    c.eq(sqView.getUint32(base + 8, Endian.little), 1, 'corner $i kind == Squircle');
    c.eq(sqView.getFloat32(base + 12, Endian.little), 0.0, 'corner $i param == 0');
  }

  // nvEmitContinuousRRect delegates to NvBoxShapeResolver (`nv_box_shape_resolve`); sharp rect skips FFI.
  final mock = _MockContinuousResolver();
  var moves = 0, lines = 0, cubics = 0, closes = 0;
  nvEmitContinuousRRect(
    10, 20, 200, 120, 0,
    moveTo: (_, __) => moves++,
    lineTo: (_, __) => lines++,
    cubicTo: (_, __, ___, ____, _____, ______) => cubics++,
    close: () => closes++,
    resolver: mock,
  );
  c.eq((moves, lines, cubics, closes), (1, 3, 0, 1), 'sharp rect skips FFI');
  c.eq(mock.resolveCalls, 0, 'sharp rect does not invoke resolver');

  moves = lines = cubics = closes = 0;
  nvEmitContinuousRRect(
    10, 20, 200, 120, 20,
    moveTo: (_, __) => moves++,
    lineTo: (_, __) => lines++,
    cubicTo: (_, __, ___, ____, _____, ______) => cubics++,
    close: () => closes++,
    resolver: mock,
  );
  c.eq(mock.resolveCalls, 1, 'continuous rrect delegates to resolver');
  c.eq((moves, lines, closes), (1, 1, 1), 'mock verbs forwarded');
  c.eq(mock.lastBytes?.length, nvBoxShapeRectByteLength, 'resolver received 68-byte rect');
  c.that(nvContinuousRRectContainsPoint(mock, 10, 20, 200, 120, 20, 110, 80), 'containsPoint delegates');
  c.eq(mock.containsCalls, 1, 'containsPoint invoked resolver once');

  // Huge double.maxFinite / infinity radii clamp to 0.5*min(w, h) before f32 encoding.
  nvEmitContinuousRRect(
    0, 0, 200, 120, double.maxFinite,
    moveTo: (_, __) {}, lineTo: (_, __) {}, cubicTo: (_, __, ___, ____, _____, ______) {}, close: () {},
    resolver: mock,
  );
  c.closeTo(ByteData.sublistView(mock.lastBytes!).getFloat32(8, Endian.little), 60.0, 1e-4, 'double.maxFinite clamped to 60');
  c.that(nvContinuousRRectContainsPoint(mock, 0, 0, 200, 120, 0, 10, 10), 'radius==0 short-circuits bounds hit');
  c.that(!nvContinuousRRectContainsPoint(mock, 0, 0, 200, 120, 0, -1, 10), 'radius==0 misses outside');

  // nvResolveScrollFadingStops.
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
