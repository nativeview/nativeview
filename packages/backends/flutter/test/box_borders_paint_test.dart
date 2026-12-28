import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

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

Future<Uint8List> _paint(
  SceneBuilder b, {
  Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{},
  int width = 120,
  int height = 100,
}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(width, height, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res));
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
