import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

Uint8List _words(List<int> ws) {
  final out = Uint8List(ws.length * 4);
  final bd = ByteData.sublistView(out);
  for (var i = 0; i < ws.length; i++) {
    bd.setUint32(i * 4, ws[i], Endian.little);
  }
  return out;
}

int _fbits(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

Uint8List _encodeBoxBorders({
  double? t, double? r, double? b, double? l,
  int? ct, int? cr, int? cb, int? cl,
  int? st, int? sr, int? sb, int? sl,
  bool logicalInline = false,
  ({double on, double off, int cap, int align})? dash,
  ({int side, double width, int color})? stripe,
}) {
  final ws = <double?>[t, r, b, l], cs = <int?>[ct, cr, cb, cl], sts = <int?>[st, sr, sb, sl];
  var sw = 0, sc = 0, ss = 0, styleBits = 0;
  for (var i = 0; i < 4; i++) {
    if (ws[i] != null) sw |= 1 << i;
    if (cs[i] != null) sc |= 1 << i;
    if (sts[i] != null) {
      ss |= 1 << i;
      styleBits |= (sts[i]! & nvBoxBordersStyleMask) << (nvBoxBordersStyleBitsShift + i * nvBoxBordersStyleBitsPerSide);
    }
  }
  final flags = (sw << nvBoxBordersSideWidthShift) |
      (sc << nvBoxBordersSideColorShift) |
      (ss << nvBoxBordersSideStyleShift) |
      styleBits |
      (logicalInline ? nvBoxBordersFlagLogicalInline : 0);
  final out = <int>[flags];
  if ((flags & nvBoxBordersAnySideMask) != 0) {
    for (var i = 0; i < 4; i++) {
      out.add(ws[i] != null ? _fbits(ws[i]!) : 0);
    }
    for (var i = 0; i < 4; i++) {
      out.add(cs[i] ?? 0);
    }
  }
  if (dash != null) {
    final meta = (dash.cap & nvBoxBordersDashCapMask) |
        ((dash.align & nvBoxBordersDashAlignMask) << nvBoxBordersDashAlignShift);
    out.addAll(<int>[_fbits(dash.on), _fbits(dash.off), meta]);
  }
  if (stripe != null) {
    final wh = (stripe.width * 100.0).round();
    final meta = ((stripe.side & nvBoxBordersStripeSideMask) << nvBoxBordersStripeSideShift) |
        (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift) |
        ((wh & nvBoxBordersStripeWidthMask) << nvBoxBordersStripeWidthShift);
    out.addAll(<int>[stripe.color, meta]);
  }
  final bytes = _words(out);
  expect(NvBoxBordersView.tryDecode(bytes), isNotNull, reason: 'encoded nv.res.box_borders must validate');
  return bytes;
}

bool _isRed((int, int, int, int) p) => p.$1 > 210 && p.$2 < 45 && p.$3 < 45;
bool _isBlue((int, int, int, int) p) => p.$3 > 210 && p.$1 < 45 && p.$2 < 45;
bool _isWhite((int, int, int, int) p) => p.$1 > 235 && p.$2 > 235 && p.$3 > 235;
bool _isGray((int, int, int, int) p, int v) =>
    (p.$1 - v).abs() <= 18 && (p.$2 - v).abs() <= 18 && (p.$3 - v).abs() <= 18;

Future<Uint8List> _paintBox({
  int width = 100,
  int height = 100,
  Rect box = const Rect.fromLTWH(10, 10, 80, 80),
  int? rootBg,
  int? boxBg,
  double radius = 0,
  int? cornerCurve,
  int? join,
  double borderWidth = 0,
  int? borderColor,
  int? borderStyle,
  Uint8List? boxBorders,
  Uint8List? borderShape,
  bool rtlLayout = false,
  bool rtlFact = false,
  NvBoxShapeResolver? boxShapes,
}) {
  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble()));
  final node = b.node(box, parent: root);
  final payloads = <int, (Key64, Uint8List)>{};
  b
    ..bits(visualShape, root, VisualTable.background, rootBg ?? packRgba(255, 255, 255))
    ..bits(visualShape, node, VisualTable.background, boxBg ?? packRgba(230, 230, 230));
  if (radius > 0) b.f32(visualShape, node, VisualTable.borderRadius, radius);
  if (cornerCurve != null) b.bits(visualShape, node, VisualTable.cornerCurve, cornerCurve);
  if (join != null) b.bits(visualShape, node, VisualTable.borderCornerJoin, join);
  if (borderWidth > 0) b.f32(visualShape, node, VisualTable.borderWidth, borderWidth);
  if (borderColor != null) b.bits(visualShape, node, VisualTable.borderColor, borderColor);
  if (borderStyle != null) b.bits(visualShape, node, VisualTable.borderStyle, borderStyle);
  if (boxBorders != null) {
    b.bits(visualShape, node, VisualTable.boxBorders, 901);
    payloads[901] = (VisualTable.boxBordersResourceKind, boxBorders);
  }
  if (borderShape != null) {
    b.bits(visualShape, node, VisualTable.borderShape, 902);
    payloads[902] = (VisualTable.borderShapeResourceKind, borderShape);
  }
  if (rtlLayout) b.bits(layoutShape, node, LayoutTable.direction, NvDirection.rtl);
  if (rtlFact) b.layoutDirection(node, nvLayoutDirRtl);
  return _paint(b, width: width, height: height, payloads: payloads, boxShapes: boxShapes);
}

Future<Uint8List> _paint(
  SceneBuilder b, {
  Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{},
  NvBoxShapeResolver? boxShapes,
  int width = 120,
  int height = 100,
}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(
    width,
    height,
    (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res, boxShapes: boxShapes),
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('captureTableOverlays accumulates ancestor translate and scale/rotate transforms', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
    final translatedGroup = b.node(const Rect.fromLTWH(0, 0, 200, 200), parent: root);
    final child1 = b.node(const Rect.fromLTWH(10, 20, 80, 30), parent: translatedGroup);
    final scaledGroup = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
    final child2 = b.node(const Rect.fromLTWH(10, 10, 40, 20), parent: scaledGroup);
    b
      ..f32(transformShape, translatedGroup, TransformTable.translateX, 40)
      ..f32(transformShape, translatedGroup, TransformTable.translateY, 15)
      ..f32(transformShape, scaledGroup, TransformTable.scaleX, 2)
      ..f32(transformShape, scaledGroup, TransformTable.scaleY, 2)
      ..f32(transformShape, scaledGroup, TransformTable.originX, 0)
      ..f32(transformShape, scaledGroup, TransformTable.originY, 0)
      ..bits(visualShape, child1, VisualTable.background, packRgba(255, 0, 0))
      ..bits(visualShape, child2, VisualTable.background, packRgba(0, 255, 0));

    final capture = captureTableOverlays(b.tree(), <NvTableOverlay<NvOverlayNodeSnapshot>>[_ProbeOverlay()]);
    final s1 = capture.entries.firstWhere((e) => e.snapshot.nodeId == child1).snapshot;
    expect(s1.rect, const Rect.fromLTWH(50, 35, 80, 30));
    expect(s1.transform, isNull);

    final s2 = capture.entries.firstWhere((e) => e.snapshot.nodeId == child2).snapshot;
    expect(s2.transform, isNotNull);
    expect(s2.transform!.a, closeTo(2.0, 1e-5));
    expect(s2.transform!.d, closeTo(2.0, 1e-5));
  });

  test('dotted border renders visible background gaps and per-side borders clip to border_radius', () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 120, 80));
    final box = b.node(const Rect.fromLTWH(10, 10, 100, 60), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..bits(visualShape, box, VisualTable.background, packRgba(255, 255, 255))
      ..f32(visualShape, box, VisualTable.borderWidth, 4)
      ..bits(visualShape, box, VisualTable.borderColor, packRgba(255, 0, 0))
      ..bits(visualShape, box, VisualTable.borderStyle, NvBorderStyle.dotted);

    final px = await _paint(b, width: 120, height: 80);
    var redPx = 0, whitePx = 0;
    for (var x = 18; x < 102; x++) {
      final p = pixelAt(px, 120, x, 12);
      if (p.$1 > 200 && p.$2 < 80 && p.$3 < 80) redPx++;
      if (p.$1 > 230 && p.$2 > 230 && p.$3 > 230) whitePx++;
    }
    expect(redPx, greaterThan(8), reason: 'dotted border must paint visible red dots');
    expect(whitePx, greaterThan(8), reason: 'dotted border must leave visible white gaps');

    // Per-side border on rounded box must clip outside corner radius
    final b2 = SceneBuilder();
    final root2 = b2.node(const Rect.fromLTWH(0, 0, 100, 100));
    final rounded = b2.node(const Rect.fromLTWH(10, 10, 80, 80), parent: root2);
    final bbFlags = (0x5 << nvBoxBordersSideWidthShift) | (0x5 << nvBoxBordersSideColorShift);
    final bbBytes = _words(<int>[
      bbFlags,
      _fbits(6.0), 0, _fbits(6.0), 0,
      packRgba(255, 0, 0), 0, packRgba(0, 0, 255), 0,
    ]);
    b2
      ..bits(visualShape, root2, VisualTable.background, packRgba(255, 255, 255))
      ..bits(visualShape, rounded, VisualTable.background, packRgba(230, 230, 230))
      ..f32(visualShape, rounded, VisualTable.borderRadius, 20)
      ..bits(visualShape, rounded, VisualTable.boxBorders, 701);

    final px2 = await _paint(
      b2,
      width: 100,
      height: 100,
      payloads: <int, (Key64, Uint8List)>{701: (VisualTable.boxBordersResourceKind, bbBytes)},
    );
    final topMid = pixelAt(px2, 100, 50, 12);
    final botMid = pixelAt(px2, 100, 50, 87);
    final cornerOut = pixelAt(px2, 100, 11, 11);
    expect(topMid.$1 > 220 && topMid.$2 < 30 && topMid.$3 < 30, isTrue, reason: 'top red: $topMid');
    expect(botMid.$3 > 220 && botMid.$1 < 30 && botMid.$2 < 30, isTrue, reason: 'bottom blue: $botMid');
    expect(cornerOut.$1 > 235 && cornerOut.$2 > 235 && cornerOut.$3 > 235, isTrue, reason: 'corner clipped: $cornerOut');
  });

  test('custom rounded-even DashPattern and continuous squircle outer/inset shadows paint cleanly', () async {
    final dashMeta = nvStrokeCapRound | (nvDashAlignEven << nvBoxBordersDashAlignShift);
    final bbDash = _words(<int>[0, _fbits(10.0), _fbits(6.0), dashMeta]);
    final sh = encodeBoxShadows(<NvBoxShadow>[
      NvBoxShadow(offsetX: 6.0, offsetY: 6.0, blurRadius: 6.0, color: packRgba(0, 0, 0, 255)),
      NvBoxShadow(blurRadius: 6.0, spreadRadius: 2.0, color: packRgba(255, 0, 0, 255), inset: true),
    ]);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 140, 120));
    final card = b.node(const Rect.fromLTWH(20, 20, 80, 60), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..bits(visualShape, card, VisualTable.background, packRgba(255, 255, 255))
      ..f32(visualShape, card, VisualTable.borderRadius, 16)
      ..bits(visualShape, card, VisualTable.cornerCurve, NvCornerCurve.continuous)
      ..f32(visualShape, card, VisualTable.borderWidth, 3)
      ..bits(visualShape, card, VisualTable.borderColor, packRgba(0, 0, 255))
      ..bits(visualShape, card, VisualTable.borderStyle, NvBorderStyle.dashed)
      ..bits(visualShape, card, VisualTable.boxBorders, 801)
      ..bits(visualShape, card, VisualTable.boxShadows, 802);

    final px = await _paint(
      b,
      width: 140,
      height: 120,
      payloads: <int, (Key64, Uint8List)>{
        801: (VisualTable.boxBordersResourceKind, bbDash),
        802: (VisualTable.boxShadowsResourceKind, sh),
      },
    );
    // Outer shadow darkens pixel just outside bottom-right of card (100, 80).
    final outer = pixelAt(px, 140, 102, 82);
    expect(outer.$1 < 245, isTrue, reason: 'continuous squircle outer shadow paints outside: $outer');
    // Inset shadow tints inner edge near left padding edge red.
    final inset = pixelAt(px, 140, 24, 50);
    expect(inset.$1 > inset.$2 + 20, isTrue, reason: 'continuous squircle inset shadow tints inner edge red: $inset');
    // Dashed blue border leaves both blue dashes and non-blue gaps along top edge.
    var bluePx = 0, gapPx = 0;
    for (var x = 36; x < 84; x++) {
      final p = pixelAt(px, 140, x, 21);
      if (p.$3 > 180 && p.$1 < 80) bluePx++;
      if (p.$3 < 100 || p.$1 > 180) gapPx++;
    }
    expect(bluePx, greaterThan(4), reason: 'rounded-even dash border paints dashes');
    expect(gapPx, greaterThan(4), reason: 'rounded-even dash border leaves gaps');
  });

  test('default FlatClip 1-sided (T/R/B/L + RTL Start/End) and opposite-sided rounded borders have zero corner horns',
      () async {
    final red = packRgba(255, 0, 0), blue = packRgba(0, 0, 255);
    Future<Uint8List> side(Uint8List bb, {bool rtlL = false, bool rtlF = false}) =>
        _paintBox(radius: 20, boxBorders: bb, rtlLayout: rtlL, rtlFact: rtlF);

    final pxT = await side(_encodeBoxBorders(t: 6, ct: red));
    expect(_isRed(pixelAt(pxT, 100, 50, 12)), isTrue, reason: 'FlatClip top strip paints red');
    expect(_isWhite(pixelAt(pxT, 100, 11, 11)), isTrue, reason: 'FlatClip top clipped outside corner');
    expect(_isGray(pixelAt(pxT, 100, 15, 18), 230), isTrue, reason: 'FlatClip top zero horn at (15,18)');
    for (var y = 17; y < 90; y++) {
      for (var x = 10; x < 90; x++) {
        expect(_isRed(pixelAt(pxT, 100, x, y)), isFalse, reason: 'FlatClip top 0 horn at ($x,$y)');
      }
    }

    final pxR = await side(_encodeBoxBorders(r: 6, cr: red));
    expect(_isRed(pixelAt(pxR, 100, 87, 50)), isTrue, reason: 'FlatClip right strip paints red');
    expect(_isGray(pixelAt(pxR, 100, 81, 15), 230), isTrue, reason: 'FlatClip right zero horn');
    for (var y = 10; y < 90; y++) {
      for (var x = 10; x <= 82; x++) {
        expect(_isRed(pixelAt(pxR, 100, x, y)), isFalse, reason: 'FlatClip right 0 horn at ($x,$y)');
      }
    }

    final pxB = await side(_encodeBoxBorders(b: 6, cb: red));
    expect(_isRed(pixelAt(pxB, 100, 50, 87)), isTrue, reason: 'FlatClip bottom strip paints red');
    expect(_isGray(pixelAt(pxB, 100, 15, 81), 230), isTrue, reason: 'FlatClip bottom zero horn');
    for (var y = 10; y <= 82; y++) {
      for (var x = 10; x < 90; x++) {
        expect(_isRed(pixelAt(pxB, 100, x, y)), isFalse, reason: 'FlatClip bottom 0 horn at ($x,$y)');
      }
    }

    final pxL = await side(_encodeBoxBorders(l: 6, cl: red));
    expect(_isRed(pixelAt(pxL, 100, 12, 50)), isTrue, reason: 'FlatClip left strip paints red');
    expect(_isGray(pixelAt(pxL, 100, 18, 15), 230), isTrue, reason: 'FlatClip left zero horn');
    for (var y = 10; y < 90; y++) {
      for (var x = 17; x < 90; x++) {
        expect(_isRed(pixelAt(pxL, 100, x, y)), isFalse, reason: 'FlatClip left 0 horn at ($x,$y)');
      }
    }

    final startBytes = _encodeBoxBorders(l: 6, cl: red, logicalInline: true);
    final pxStartLtr = await side(startBytes);
    expect(_isRed(pixelAt(pxStartLtr, 100, 12, 50)), isTrue);
    expect(_isGray(pixelAt(pxStartLtr, 100, 87, 50), 230), isTrue);
    for (final (rtlL, rtlF) in const <(bool, bool)>[(true, false), (false, true)]) {
      final pxStartRtl = await side(startBytes, rtlL: rtlL, rtlF: rtlF);
      expect(_isRed(pixelAt(pxStartRtl, 100, 87, 50)), isTrue, reason: 'RTL Start maps to Right ($rtlL/$rtlF)');
      expect(_isGray(pixelAt(pxStartRtl, 100, 12, 50), 230), isTrue);
      expect(_isGray(pixelAt(pxStartRtl, 100, 81, 15), 230), isTrue, reason: 'RTL Start zero horn');
    }
    final pxEndRtl = await side(_encodeBoxBorders(r: 6, cr: red, logicalInline: true), rtlL: true);
    expect(_isRed(pixelAt(pxEndRtl, 100, 12, 50)), isTrue, reason: 'RTL End maps to Left');
    expect(_isGray(pixelAt(pxEndRtl, 100, 87, 50), 230), isTrue);
    expect(_isGray(pixelAt(pxEndRtl, 100, 18, 15), 230), isTrue, reason: 'RTL End zero horn');

    final pxOpp = await side(_encodeBoxBorders(l: 6, cl: red, r: 6, cr: blue));
    expect(_isRed(pixelAt(pxOpp, 100, 12, 50)), isTrue);
    expect(_isBlue(pixelAt(pxOpp, 100, 87, 50)), isTrue);
    expect(_isWhite(pixelAt(pxOpp, 100, 11, 11)), isTrue);
    expect(_isWhite(pixelAt(pxOpp, 100, 88, 11)), isTrue);
    for (var y = 10; y < 90; y++) {
      for (var x = 17; x <= 82; x++) {
        final p = pixelAt(pxOpp, 100, x, y);
        expect(_isRed(p) || _isBlue(p), isFalse, reason: 'opposite FlatClip 0 horn at ($x,$y): $p');
      }
    }
  });

  test('FollowCurve opt-out paints curved corner arc horn pixels on isolated 1-sided borders', () async {
    final red = packRgba(255, 0, 0);
    final pxL = await _paintBox(
      radius: 20, join: NvBorderCornerJoin.followCurve, boxBorders: _encodeBoxBorders(l: 6, cl: red),
    );
    expect(_isRed(pixelAt(pxL, 100, 12, 50)), isTrue);
    expect(_isWhite(pixelAt(pxL, 100, 11, 11)), isTrue);
    expect(_isRed(pixelAt(pxL, 100, 18, 15)), isTrue, reason: 'FollowCurve left curves around TL corner');
    var hornPx = 0;
    for (var y = 10; y <= 24; y++) {
      for (var x = 17; x <= 29; x++) {
        if (_isRed(pixelAt(pxL, 100, x, y))) hornPx++;
      }
    }
    expect(hornPx, greaterThan(10), reason: 'FollowCurve left must paint curved corner arc pixels');
    expect(_isGray(pixelAt(pxL, 100, 24, 24), 230), isTrue, reason: 'interior past inner ellipse stays fill');

    final pxT = await _paintBox(
      radius: 20, join: NvBorderCornerJoin.followCurve, boxBorders: _encodeBoxBorders(t: 6, ct: red),
    );
    expect(_isRed(pixelAt(pxT, 100, 15, 18)), isTrue, reason: 'FollowCurve top curves around TL corner');
  });

  test('4-sided SpinnerRecipe (colored & transparent track) and 2-sided L-corner render smooth curved arcs', () async {
    final white = packRgba(255, 255, 255), blue = packRgba(0, 0, 255), gray = packRgba(160, 160, 160), red = packRgba(255, 0, 0);

    // Colored-track SpinnerRecipe: rounded-full (radius=9999 on 60x60), border-4 border-gray border-t-blue.
    final px1 = await _paintBox(
      width: 80, height: 80, box: const Rect.fromLTWH(10, 10, 60, 60), boxBg: white,
      radius: 9999, borderWidth: 4, borderColor: gray, boxBorders: _encodeBoxBorders(ct: blue),
    );
    expect(_isBlue(pixelAt(px1, 80, 40, 12)), isTrue, reason: 'Spinner top apex (40,12) is blue');
    expect(_isBlue(pixelAt(px1, 80, 26, 16)), isTrue, reason: 'Spinner curved -30deg arc (26,16) is blue');
    expect(_isBlue(pixelAt(px1, 80, 54, 16)), isTrue, reason: 'Spinner curved +30deg arc (54,16) is blue');
    expect(_isWhite(pixelAt(px1, 80, 40, 17)), isTrue, reason: 'zero flat chord inside top arc');
    expect(_isGray(pixelAt(px1, 80, 68, 40), 160), isTrue, reason: 'Spinner right track is gray');
    expect(_isGray(pixelAt(px1, 80, 40, 68), 160), isTrue, reason: 'Spinner bottom track is gray');
    expect(_isGray(pixelAt(px1, 80, 12, 40), 160), isTrue, reason: 'Spinner left track is gray');
    expect(_isGray(pixelAt(px1, 80, 60, 60), 160), isTrue, reason: '4:30 track join seamless gray');
    expect(_isGray(pixelAt(px1, 80, 20, 60), 160), isTrue, reason: '7:30 track join seamless gray');

    // Transparent-track SpinnerRecipe: border-4 border-transparent border-t-blue stays curved.
    final px2 = await _paintBox(
      width: 80, height: 80, box: const Rect.fromLTWH(10, 10, 60, 60), boxBg: white,
      radius: 9999, borderWidth: 4, borderColor: packRgba(0, 0, 0, 0), boxBorders: _encodeBoxBorders(ct: blue),
    );
    expect(_isBlue(pixelAt(px2, 80, 40, 12)), isTrue);
    expect(_isBlue(pixelAt(px2, 80, 26, 16)), isTrue, reason: 'transparent-track spinner curved at -30deg');
    expect(_isBlue(pixelAt(px2, 80, 54, 16)), isTrue, reason: 'transparent-track spinner curved at +30deg');
    expect(_isWhite(pixelAt(px2, 80, 68, 40)), isTrue, reason: 'transparent right track stays white');
    expect(_isWhite(pixelAt(px2, 80, 40, 68)), isTrue, reason: 'transparent bottom track stays white');

    // 2-sided L-corner (T + L, 6px red, radius=20): continuous curved TL arc with zero gap/seam.
    final px3 = await _paintBox(radius: 20, boxBorders: _encodeBoxBorders(t: 6, ct: red, l: 6, cl: red));
    expect(_isRed(pixelAt(px3, 100, 50, 12)), isTrue);
    expect(_isRed(pixelAt(px3, 100, 12, 50)), isTrue);
    expect(_isRed(pixelAt(px3, 100, 17, 17)), isTrue, reason: 'L-corner 45deg arc (17,17) solid red');
  });

  test('EdgeStripe paints flush padding-box accent stripe with 1px border (LTR & RTL) and borderless', () async {
    final rootGray = packRgba(200, 200, 200), white = packRgba(255, 255, 255);
    final red = packRgba(255, 0, 0), blue = packRgba(0, 0, 255);
    Future<Uint8List> card(int side, {double bw = 1.0, bool rtlL = false, bool rtlF = false}) => _paintBox(
      width: 120, height: 80, box: const Rect.fromLTWH(10, 10, 100, 60),
      rootBg: rootGray, boxBg: white, radius: 16, borderWidth: bw, borderColor: red,
      boxBorders: _encodeBoxBorders(stripe: (side: side, width: 4.0, color: blue)),
      rtlLayout: rtlL, rtlFact: rtlF,
    );

    final pxLtr = await card(nvEdgeStripeSideStart);
    expect(_isRed(pixelAt(pxLtr, 120, 10, 40)), isTrue, reason: '1px outer left border intact at x=10');
    for (var x = 11; x <= 14; x++) {
      expect(_isBlue(pixelAt(pxLtr, 120, x, 40)), isTrue, reason: '4px padding-box stripe blue at x=$x');
    }
    expect(_isWhite(pixelAt(pxLtr, 120, 15, 40)), isTrue, reason: 'card fill starts at x=15');
    expect(_isRed(pixelAt(pxLtr, 120, 109, 40)), isTrue, reason: '1px outer right border intact');
    expect(_isRed(pixelAt(pxLtr, 120, 60, 10)), isTrue, reason: '1px outer top border intact');
    expect(_isRed(pixelAt(pxLtr, 120, 60, 69)), isTrue, reason: '1px outer bottom border intact');
    expect(_isGray(pixelAt(pxLtr, 120, 11, 11), 200), isTrue, reason: 'outer corner stays root gray');
    expect(_isWhite(pixelAt(pxLtr, 120, 16, 15)), isTrue, reason: 'zero stripe corner horn past x=15');
    expect(_isBlue(pixelAt(pxLtr, 120, 14, 18)), isTrue, reason: 'stripe fills inside inner r=15 corner');
    for (var y = 10; y < 70; y++) {
      for (var x = 16; x < 110; x++) {
        expect(_isBlue(pixelAt(pxLtr, 120, x, y)), isFalse, reason: 'zero stripe horn past x=15 at ($x,$y)');
      }
    }
    for (var y = 10; y <= 26; y++) {
      for (var x = 10; x <= 26; x++) {
        final dx = x + 0.5 - 26.0, dy = y + 0.5 - 26.0;
        if (math.sqrt(dx * dx + dy * dy) >= 15.5) {
          expect(_isBlue(pixelAt(pxLtr, 120, x, y)), isFalse, reason: 'no stripe bleed across 1px border at ($x,$y)');
        }
      }
    }

    for (final (rtlL, rtlF) in const <(bool, bool)>[(true, false), (false, true)]) {
      final pxRtl = await card(nvEdgeStripeSideStart, rtlL: rtlL, rtlF: rtlF);
      expect(_isRed(pixelAt(pxRtl, 120, 109, 40)), isTrue, reason: 'RTL 1px outer right border intact ($rtlL/$rtlF)');
      for (var x = 105; x <= 108; x++) {
        expect(_isBlue(pixelAt(pxRtl, 120, x, 40)), isTrue, reason: 'RTL padding-box stripe blue at x=$x');
      }
      expect(_isWhite(pixelAt(pxRtl, 120, 104, 40)), isTrue);
      expect(_isWhite(pixelAt(pxRtl, 120, 12, 40)), isTrue);
      expect(_isRed(pixelAt(pxRtl, 120, 10, 40)), isTrue);
    }

    final pxNoBorder = await card(nvEdgeStripeSideStart, bw: 0.0);
    for (var x = 10; x <= 13; x++) {
      expect(_isBlue(pixelAt(pxNoBorder, 120, x, 40)), isTrue, reason: 'borderless stripe flush at x=$x');
    }
    expect(_isWhite(pixelAt(pxNoBorder, 120, 14, 40)), isTrue);
    expect(_isGray(pixelAt(pxNoBorder, 120, 11, 11), 200), isTrue);
    expect(_isWhite(pixelAt(pxNoBorder, 120, 15, 15)), isTrue, reason: 'borderless stripe zero horn past x=14');

    final pxEndRtl = await card(nvEdgeStripeSideEnd, bw: 0.0, rtlL: true);
    expect(_isBlue(pixelAt(pxEndRtl, 120, 11, 40)), isTrue, reason: 'RTL End stripe maps to Left');
    expect(_isWhite(pixelAt(pxEndRtl, 120, 108, 40)), isTrue);

    final pxTop = await card(nvEdgeStripeSideTop, bw: 0.0);
    expect(_isBlue(pixelAt(pxTop, 120, 60, 11)), isTrue);
    expect(_isWhite(pixelAt(pxTop, 120, 60, 14)), isTrue);
  });

  test('continuous squircle, BoxShape::Inset/Circle, and mixed FlatClip + dashed DashPattern paint cleanly', () async {
    final white = packRgba(255, 255, 255), red = packRgba(255, 0, 0), blue = packRgba(0, 0, 255), gray = packRgba(160, 160, 160);

    final sqFlat = await _paintBox(
      radius: 20, cornerCurve: NvCornerCurve.continuous, join: NvBorderCornerJoin.flatClip,
      boxBorders: _encodeBoxBorders(l: 6, cl: red),
    );
    expect(_isRed(pixelAt(sqFlat, 100, 12, 50)), isTrue);
    expect(_isGray(pixelAt(sqFlat, 100, 18, 15), 230), isTrue, reason: 'squircle FlatClip zero horn');
    final sqFollow = await _paintBox(
      radius: 20, cornerCurve: NvCornerCurve.continuous, join: NvBorderCornerJoin.followCurve,
      boxBorders: _encodeBoxBorders(l: 6, cl: red),
    );
    expect(_isRed(pixelAt(sqFollow, 100, 18, 15)), isTrue, reason: 'squircle FollowCurve paints horn');

    final pxMix = await _paintBox(
      width: 120, height: 80, box: const Rect.fromLTWH(10, 10, 100, 60), boxBg: white, radius: 14,
      boxBorders: _encodeBoxBorders(
        t: 4, ct: red, st: NvBorderStyle.solid, b: 4, cb: blue, sb: NvBorderStyle.dashed,
        dash: (on: 8.0, off: 6.0, cap: nvStrokeCapRound, align: nvDashAlignEven),
      ),
    );
    expect(_isRed(pixelAt(pxMix, 120, 60, 11)), isTrue, reason: 'mixed top flat-clipped solid red');
    expect(_isWhite(pixelAt(pxMix, 120, 14, 16)), isTrue, reason: 'mixed top zero corner horn');
    var blueDashes = 0, whiteGaps = 0;
    for (var x = 28; x < 92; x++) {
      final p = pixelAt(pxMix, 120, x, 68);
      if (_isBlue(p)) blueDashes++;
      if (_isWhite(p)) whiteGaps++;
    }
    expect(blueDashes, greaterThan(6));
    expect(whiteGaps, greaterThan(6));

    final api = RuntimeApi.open(runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'));
    final resolver = BoxShapeFfiResolver(api);
    try {
      final insetBytes = encodeBoxShapeInset(10, 10, 10, 10, 12);
      final pxIn = await _paintBox(
        box: const Rect.fromLTWH(0, 0, 100, 100), borderShape: insetBytes, boxShapes: resolver,
        borderWidth: 2, borderColor: red,
        boxBorders: _encodeBoxBorders(stripe: (side: nvEdgeStripeSideLeft, width: 4.0, color: blue)),
      );
      expect(_isWhite(pixelAt(pxIn, 100, 5, 50)), isTrue, reason: 'outside BoxShape::Inset stays white');
      expect(_isRed(pixelAt(pxIn, 100, 11, 50)), isTrue, reason: 'BoxShape::Inset 2px border at x=11');
      expect(_isBlue(pixelAt(pxIn, 100, 13, 50)), isTrue, reason: 'BoxShape::Inset EdgeStripe at x=13');
      expect(_isGray(pixelAt(pxIn, 100, 17, 50), 230), isTrue);

      final pxInFlat = await _paintBox(
        box: const Rect.fromLTWH(0, 0, 100, 100), borderShape: insetBytes, boxShapes: resolver,
        boxBorders: _encodeBoxBorders(l: 4, cl: red),
      );
      expect(_isRed(pixelAt(pxInFlat, 100, 12, 50)), isTrue, reason: 'BoxShape::Inset FlatClip anchored to contour');
      expect(_isGray(pixelAt(pxInFlat, 100, 17, 13), 230), isTrue, reason: 'BoxShape::Inset FlatClip zero horn');

      final pxCir = await _paintBox(
        width: 80, height: 80, box: const Rect.fromLTWH(10, 10, 60, 60), boxBg: white,
        borderShape: encodeBoxShapeCircle(0.5, 0.5, 0.5), boxShapes: resolver,
        borderWidth: 4, borderColor: gray, boxBorders: _encodeBoxBorders(ct: blue),
      );
      expect(_isBlue(pixelAt(pxCir, 80, 40, 12)), isTrue, reason: 'BoxShape::Circle spinner apex blue');
      expect(_isBlue(pixelAt(pxCir, 80, 26, 16)), isTrue, reason: 'BoxShape::Circle spinner -30deg blue');
      expect(_isGray(pixelAt(pxCir, 80, 68, 40), 160), isTrue, reason: 'BoxShape::Circle spinner right gray');
    } finally {
      resolver.dispose();
    }
  });

  testWidgets('RepaintBoundary widget render captures EdgeStripe + 1px border pixels via toByteData', (tester) async {
    final red = packRgba(255, 0, 0), blue = packRgba(0, 0, 255);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 120, 80));
    final card = b.node(const Rect.fromLTWH(10, 10, 100, 60), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(220, 220, 220))
      ..bits(visualShape, card, VisualTable.background, packRgba(255, 255, 255))
      ..f32(visualShape, card, VisualTable.borderRadius, 16)
      ..f32(visualShape, card, VisualTable.borderWidth, 1)
      ..bits(visualShape, card, VisualTable.borderColor, red)
      ..bits(visualShape, card, VisualTable.boxBorders, 950);
    final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
      950: (
        VisualTable.boxBordersResourceKind,
        _encodeBoxBorders(stripe: (side: nvEdgeStripeSideStart, width: 4.0, color: blue)),
      ),
    });
    final key = GlobalKey();
    final painter = NvScenePainter();
    addTearDown(painter.dispose);
    await tester.pumpWidget(
      Align(
        alignment: Alignment.topLeft,
        child: RepaintBoundary(
          key: key,
          child: SizedBox(width: 120, height: 80, child: CustomPaint(painter: _SceneCustomPainter(painter, b.tree(), res))),
        ),
      ),
    );
    final bytes = await tester.runAsync(() async {
      final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
      final img = await boundary.toImage();
      try {
        final bd = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
        return bd!.buffer.asUint8List(bd.offsetInBytes, bd.lengthInBytes);
      } finally {
        img.dispose();
      }
    });
    expect(bytes, isNotNull);
    expect(_isRed(pixelAt(bytes!, 120, 10, 40)), isTrue, reason: 'widget render 1px border intact');
    expect(_isBlue(pixelAt(bytes, 120, 12, 40)), isTrue, reason: 'widget render 4px EdgeStripe blue');
    expect(_isWhite(pixelAt(bytes, 120, 15, 40)), isTrue, reason: 'widget render interior white');
  });
}

final class _SceneCustomPainter extends CustomPainter {
  _SceneCustomPainter(this.painter, this.tree, this.resources);
  final NvScenePainter painter;
  final NvSceneTree tree;
  final NvSceneResources resources;
  @override
  void paint(Canvas canvas, Size size) => painter.paint(canvas, tree, Offset.zero, resources: resources);
  @override
  bool shouldRepaint(covariant _SceneCustomPainter oldDelegate) => false;
}

final class _ProbeSnapshot extends NvOverlayNodeSnapshot {
  const _ProbeSnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
  });
}

final class _ProbeOverlay extends NvTableOverlay<_ProbeSnapshot> {
  @override
  Key64 get tableKey => VisualTable.key;

  @override
  _ProbeSnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) =>
      _ProbeSnapshot(
        nodeId: tree.s.nodeId(index),
        rect: visualRect,
        textStyle: textStyle,
        visible: visible,
        disabled: disabled,
        zOrder: zOrder,
        clipRect: clipRect,
        transform: transform,
      );

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _ProbeSnapshot snapshot) =>
      const SizedBox.shrink();
}
