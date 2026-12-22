import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/canvas_keys.dart';
import 'package:nativeview_flutter/src/scene_transform_3d.dart';

import 'src/support.dart';

const _white = (255, 255, 255, 255);
const _red = (255, 0, 0, 255);
const _green = (0, 255, 0, 255);
const _blue = (0, 0, 255, 255);

void _fill(SceneBuilder b, int node, int color) => b.bits(visualShape, node, VisualTable.background, color);

Future<Uint8List> _paint(
  SceneBuilder b, {
  Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{},
  int width = 100,
  int height = 100,
}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(width, height, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res));
}

final class _KeyFakeController extends ChangeNotifier implements NvCanvasController {
  _KeyFakeController(this._scene);

  final SceneReader _scene;
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  int traverseCount = 0;
  bool consumeKeys = true;
  bool _disposed = false;

  void setFocused(int id) => _focused.value = id;

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  void reportFocus(int nodeId, {required bool focused}) {
    _focused.value = focused ? nodeId : (_focused.value == nodeId ? 0 : _focused.value);
  }
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool traverseFocus({required bool reverse, int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView}) {
    traverseCount++;
    return true;
  }
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) {
    dispatched.add(RuntimeEvent.key(
      down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp,
      focusedNodeId != 0 ? focusedNodeId : rootNodeId,
      key,
      code,
      modifiers: repeat ? nvEventFlagModRepeat : 0,
    ));
    return true;
  }
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => true;
  @override
  bool forwardKey(String key, String code,
      {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) {
    dispatched.add(RuntimeEvent.key(
      down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp,
      focusedNodeId != 0 ? focusedNodeId : rootNodeId,
      key,
      code,
      modifiers: modifiers,
      composing: composing,
      keyCode: keyCode,
    ));
    return consumeKeys;
  }
  @override
  void dispose() {
    _disposed = true;
    _close.dispose();
    _focused.dispose();
    super.dispose();
  }
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void main() {
  group('Box shadows (nv.res.box_shadows)', () {
    test('outer box shadow paints offset/spread/blur outside transparent box without interior bleed', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(20, 20, 40, 40), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      // Transparent box: outer shadow MUST be clipped outside the box body (CSS Backgrounds 3 §7.1).
      b.bits(visualShape, box, VisualTable.boxShadows, 1);

      final payloads = <int, (Key64, Uint8List)>{
        1: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows(<NvBoxShadow>[
            NvBoxShadow(offsetX: 10, offsetY: 10, blurRadius: 0, spreadRadius: 2, color: packRgba(0, 0, 255)),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 40, 40), _white, reason: 'transparent box interior stays unshadowed');
      expect(pixelAt(px, 100, 65, 45), _blue, reason: 'outer shadow paints to the right at offset + spread');
      expect(pixelAt(px, 100, 45, 65), _blue, reason: 'outer shadow paints below at offset + spread');
      expect(pixelAt(px, 100, 5, 5), _white, reason: 'outside shadow reach stays background');
    });

    test('outer shadows stack back-to-front (first shadow on top) and blur softens edges', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(25, 25, 30, 30), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, box, packRgba(255, 255, 255));
      b.bits(visualShape, box, VisualTable.boxShadows, 2);

      final payloads = <int, (Key64, Uint8List)>{
        2: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows(<NvBoxShadow>[
            NvBoxShadow(offsetX: 8, offsetY: 0, blurRadius: 0, spreadRadius: 0, color: packRgba(255, 0, 0)),
            NvBoxShadow(offsetX: 16, offsetY: 0, blurRadius: 8, spreadRadius: 0, color: packRgba(0, 0, 255)),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 60, 40), _red, reason: 'shadow[0] paints on top of shadow[1]');
      final (r, g, bl, _) = pixelAt(px, 100, 71, 40);
      expect(bl > r && r < 250 && g < 250, isTrue, reason: 'blurred shadow[1] tints edge pixels blue ($r,$g,$bl)');
    });

    test('inset box shadow paints inside padding box only and collapses to solid fill when spread fills box', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final ringBox = b.node(const Rect.fromLTWH(10, 10, 40, 40), parent: root);
      final solidBox = b.node(const Rect.fromLTWH(60, 10, 30, 30), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, ringBox, packRgba(255, 255, 255));
      _fill(b, solidBox, packRgba(255, 255, 255));
      b
        ..f32(visualShape, ringBox, VisualTable.borderWidth, 2)
        ..bits(visualShape, ringBox, VisualTable.borderColor, packRgba(0, 0, 0))
        ..bits(visualShape, ringBox, VisualTable.boxShadows, 10)
        ..bits(visualShape, solidBox, VisualTable.boxShadows, 11);

      final payloads = <int, (Key64, Uint8List)>{
        10: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows(<NvBoxShadow>[
            NvBoxShadow(offsetX: 6, offsetY: 6, blurRadius: 0, spreadRadius: 0, color: packRgba(0, 255, 0), inset: true),
          ]),
        ),
        11: (
          VisualTable.boxShadowsResourceKind,
          encodeBoxShadows(<NvBoxShadow>[
            NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 0, spreadRadius: 20, color: packRgba(255, 0, 0), inset: true),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 5, 25), _white, reason: 'inset shadow never leaks outside box');
      expect(pixelAt(px, 100, 14, 25), _green, reason: 'inset shadow paints inside left padding edge');
      expect(pixelAt(px, 100, 30, 30), _white, reason: 'inset cutout hole preserves background');
      expect(pixelAt(px, 100, 75, 25), _red, reason: 'collapsed inset hole fills entire padding box');
    });
  });

  group('Background fill gradients (nv.res.background_fill)', () {
    test('linear gradient paints CSS angle endpoints and interpolates stops', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      _fill(b, root, packRgba(255, 255, 255));
      b.bits(visualShape, root, VisualTable.backgroundFill, 20);

      final payloads = <int, (Key64, Uint8List)>{
        20: (
          VisualTable.backgroundFillResourceKind,
          encodeLinearBackgroundFill(90, <(double, int)>[
            (1.0, packRgba(0, 0, 255)),
            (0.0, packRgba(255, 0, 0)),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      final left = pixelAt(px, 100, 1, 50);
      final mid = pixelAt(px, 100, 50, 50);
      final right = pixelAt(px, 100, 98, 50);
      expect(left.$1 > 240 && left.$3 < 15, isTrue, reason: 'left start is red ($left)');
      expect(mid.$1 > 100 && mid.$1 < 160 && mid.$3 > 100 && mid.$3 < 160, isTrue, reason: 'midpoint blends ($mid)');
      expect(right.$3 > 240 && right.$1 < 15, isTrue, reason: 'right end is blue ($right)');
    });

    test('elliptical radial gradient respects center and rx != ry and falls back cleanly on invalid payload', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final ellipse = b.node(const Rect.fromLTWH(0, 0, 100, 50), parent: root);
      final fallback = b.node(const Rect.fromLTWH(0, 60, 40, 40), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, fallback, packRgba(0, 255, 0));
      b
        ..bits(visualShape, ellipse, VisualTable.backgroundFill, 21)
        ..bits(visualShape, fallback, VisualTable.backgroundFill, 22);

      final payloads = <int, (Key64, Uint8List)>{
        21: (
          VisualTable.backgroundFillResourceKind,
          encodeRadialBackgroundFill(0.5, 0.5, 1.0, <(double, int)>[
            (0.0, packRgba(255, 0, 0)),
            (1.0, packRgba(0, 0, 255)),
          ]),
        ),
        22: (VisualTable.backgroundFillResourceKind, Uint8List.fromList(const <int>[99, 0, 0, 0, 0, 0, 0, 0])),
      };
      final px = await _paint(b, payloads: payloads);
      final center = pixelAt(px, 100, 50, 25);
      final topEdge = pixelAt(px, 100, 50, 1);
      final halfwayX = pixelAt(px, 100, 75, 25);
      expect(center.$1 > 240 && center.$3 < 15, isTrue, reason: 'radial center is red ($center)');
      expect(topEdge.$3 > 230 && topEdge.$1 < 30, isTrue, reason: 'minor axis reaches outer blue at y=1 ($topEdge)');
      expect(halfwayX.$1 > 100 && halfwayX.$3 > 100, isTrue,
          reason: 'major axis (rx=50) is midway at x=75 ($halfwayX)');
      expect(pixelAt(px, 100, 20, 80), _green, reason: 'corrupt fill payload falls back to Visual.background');
    });

    test('conic gradient starts at 12 o clock and sweeps clockwise', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      _fill(b, root, packRgba(255, 255, 255));
      b.bits(visualShape, root, VisualTable.backgroundFill, 23);

      final payloads = <int, (Key64, Uint8List)>{
        23: (
          VisualTable.backgroundFillResourceKind,
          encodeConicBackgroundFill(0.5, 0.5, 0.0, <(double, int)>[
            (0.0, packRgba(255, 0, 0)),
            (0.25, packRgba(255, 0, 0)),
            (0.25, packRgba(0, 255, 0)),
            (0.50, packRgba(0, 255, 0)),
            (0.50, packRgba(0, 0, 255)),
            (0.75, packRgba(0, 0, 255)),
            (0.75, packRgba(255, 255, 0)),
            (1.0, packRgba(255, 255, 0)),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      final q1 = pixelAt(px, 100, 75, 25); // top-right (0..90 deg) -> red
      final q2 = pixelAt(px, 100, 75, 75); // bottom-right (90..180 deg) -> green
      final q3 = pixelAt(px, 100, 25, 75); // bottom-left (180..270 deg) -> blue
      final q4 = pixelAt(px, 100, 25, 25); // top-left (270..360 deg) -> yellow
      expect(q1.$1 > 240 && q1.$2 < 15 && q1.$3 < 15, isTrue, reason: 'top-right is red ($q1)');
      expect(q2.$2 > 240 && q2.$1 < 15 && q2.$3 < 15, isTrue, reason: 'bottom-right is green ($q2)');
      expect(q3.$3 > 240 && q3.$1 < 15 && q3.$2 < 15, isTrue, reason: 'bottom-left is blue ($q3)');
      expect(q4.$1 > 240 && q4.$2 > 240 && q4.$3 < 15, isTrue, reason: 'top-left is yellow ($q4)');
    });

    test('conic gradient preserves true isotropic 45deg angle and hard stops on non-square 200x100 box', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 200, 100));
      _fill(b, root, packRgba(255, 255, 255));
      b.bits(visualShape, root, VisualTable.backgroundFill, 26);

      final payloads = <int, (Key64, Uint8List)>{
        26: (
          VisualTable.backgroundFillResourceKind,
          encodeConicBackgroundFill(0.5, 0.5, math.pi / 4.0, <(double, int)>[
            (0.0, packRgba(255, 0, 0)),
            (0.5, packRgba(255, 0, 0)),
            (0.5, packRgba(0, 0, 255)),
            (1.0, packRgba(0, 0, 255)),
          ]),
        ),
      };
      final px = await _paint(b, payloads: payloads, width: 200, height: 100);
      // Center (100, 50). True 45deg ray goes through (100 + d, 50 - d).
      // (140, 20) is dx=40, dy=-30 (~53deg CW from 12 o'clock) -> red half;
      // (120, 10) is dx=20, dy=-40 (~26.6deg CW from 12 o'clock) -> blue half.
      final past45 = pixelAt(px, 200, 140, 20);
      final before45 = pixelAt(px, 200, 120, 10);
      expect(past45.$1 > 240 && past45.$3 < 15, isTrue, reason: 'dx=40,dy=-30 (53deg) must be red ($past45)');
      expect(before45.$3 > 240 && before45.$1 < 15, isTrue, reason: 'dx=20,dy=-40 (26.6deg) must be blue ($before45)');
    });

    test('nvSafeSkewDeg uses truncated remainder (-90, -270, 180) and guards nvTransformHasOps', () {
      expect(nvSafeSkewDeg(-90.0), closeTo(-89.9, 1e-6));
      expect(nvSafeSkewDeg(-270.0), closeTo(-89.9, 1e-6));
      expect(nvSafeSkewDeg(90.0), closeTo(89.9, 1e-6));
      expect(nvSafeSkewDeg(270.0), closeTo(89.9, 1e-6));
      expect(nvSafeSkewDeg(180.0), equals(0.0));
      expect(nvSafeSkewDeg(-180.0), equals(0.0));
      expect(nvSafeSkewDeg(135.0), closeTo(-45.0, 1e-6));
      expect(nvSafeSkewDeg(-135.0), closeTo(45.0, 1e-6));
      expect(nvSafeSkewDeg(double.nan), equals(0.0));

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      b.f32(transformShape, root, TransformTable.skewX, 180.0);
      final tree = b.tree();
      final tf = tree.transform!;
      final row = tree.s.rowOf(tf, root);
      expect(nvTransformHasOps(tf, row), isFalse, reason: 'skewX=180deg reduces to 0 and must be identity');
    });

    test('wide-gamut Display P3 solid background fill converts primaries vs sRGB', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final p3Box = b.node(const Rect.fromLTWH(0, 0, 50, 100), parent: root);
      final srgbBox = b.node(const Rect.fromLTWH(50, 0, 50, 100), parent: root);
      b
        ..bits(visualShape, p3Box, VisualTable.backgroundFill, 23)
        ..bits(visualShape, srgbBox, VisualTable.backgroundFill, 24);
      final payloads = <int, (Key64, Uint8List)>{
        23: (
          VisualTable.backgroundFillResourceKind,
          encodeWideSolidBackgroundFill(NvColorSpace.displayP3, 1.0, 0.25, 0.0, 1.0),
        ),
        24: (
          VisualTable.backgroundFillResourceKind,
          encodeWideSolidBackgroundFill(NvColorSpace.srgb, 1.0, 0.25, 0.0, 1.0),
        ),
      };
      final px = await _paint(b, payloads: payloads);
      final p3 = pixelAt(px, 100, 25, 50);
      final srgb = pixelAt(px, 100, 75, 50);
      expect(p3.$1 == 255 && p3.$2 > 10 && p3.$2 < 45 && p3.$3 == 0 && p3.$4 == 255, isTrue,
          reason: 'Display P3 (1.0, 0.25, 0.0) maps to deeper red-orange ($p3)');
      expect(srgb.$1 == 255 && srgb.$2 >= 60 && srgb.$2 <= 68 && srgb.$3 == 0 && srgb.$4 == 255, isTrue,
          reason: 'sRGB (1.0, 0.25, 0.0) stays at g≈64 ($srgb)');
      expect(p3.$2 < srgb.$2 - 20, isTrue, reason: 'Display P3 must differ from sRGB ($p3 vs $srgb)');
    });

    test('BoxBorders paints per-side borders, decoupled ring+offset, and outline without collision', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(20, 20, 60, 60), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, box, packRgba(240, 240, 240));
      b
        ..bits(visualShape, box, VisualTable.boxBorders, 77)
        ..f32(visualShape, box, VisualTable.outlineWidth, 3)
        ..f32(visualShape, box, VisualTable.outlineOffset, 10)
        ..bits(visualShape, box, VisualTable.outlineColor, packRgba(255, 0, 255));
      // flags: top+bottom widths (0x5) & colors (0x5<<4), plus ring width/color/offset_width/offset_color.
      final flags = (0x5 << nvBoxBordersSideWidthShift) |
          (0x5 << nvBoxBordersSideColorShift) |
          nvBoxBordersFlagRingWidth |
          nvBoxBordersFlagRingColor |
          nvBoxBordersFlagRingOffsetWidth |
          nvBoxBordersFlagRingOffsetColor;
      final buf = ByteData(13 * 4);
      buf.setUint32(0, flags, Endian.little);
      buf.setFloat32(4, 6.0, Endian.little); // top width
      buf.setFloat32(12, 6.0, Endian.little); // bottom width
      buf.setUint32(20, packRgba(255, 0, 0), Endian.little); // top color = red
      buf.setUint32(28, packRgba(0, 0, 255), Endian.little); // bottom color = blue
      buf.setFloat32(36, 4.0, Endian.little); // ring width
      buf.setUint32(40, packRgba(0, 255, 0), Endian.little); // ring color = green
      buf.setFloat32(44, 3.0, Endian.little); // ring offset width
      buf.setUint32(48, packRgba(255, 255, 0), Endian.little); // ring offset color = yellow
      final payloads = <int, (Key64, Uint8List)>{
        77: (VisualTable.boxBordersResourceKind, buf.buffer.asUint8List()),
      };
      final px = await _paint(b, payloads: payloads, width: 100, height: 100);
      expect(pixelAt(px, 100, 50, 22), _red, reason: 'top per-side border must be red');
      expect(pixelAt(px, 100, 50, 77), _blue, reason: 'bottom per-side border must be blue');
      expect(pixelAt(px, 100, 22, 50), (240, 240, 240, 255), reason: 'unset left border stays box fill');
      expect(pixelAt(px, 100, 50, 18), (255, 255, 0, 255), reason: 'ring offset band must be yellow');
      expect(pixelAt(px, 100, 50, 14), _green, reason: 'focus ring band must be green');
      expect(pixelAt(px, 100, 50, 8), (255, 0, 255, 255), reason: 'outline must coexist with focus ring');
    });
  });

  group('Transform-aware hit testing & S*R paint parity', () {
    test('deepestAt honors translate, scale, rotate (S*R), custom origin, nested transforms, and singular scale',
        () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final moved = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root);
      final scaledRotated = b.node(const Rect.fromLTWH(30, 30, 20, 10), parent: root);
      final parentGroup = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      final nestedChild = b.node(const Rect.fromLTWH(10, 10, 10, 10), parent: parentGroup);
      final singular = b.node(const Rect.fromLTWH(70, 70, 20, 20), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, scaledRotated, packRgba(255, 0, 0));
      b
        ..f32(transformShape, moved, TransformTable.translateX, 60)
        ..f32(transformShape, moved, TransformTable.translateY, 10)
        // Non-uniform scale + 90deg rotate around top-left origin (0, 0):
        // M = T(30,30) * S(2, 1) * R(90deg) * T(-30,-30)
        // Maps local (dx, dy) -> (30 - 2*dy, 30 + dx), so box [0..20]x[0..10] paints on [10..30]x[30..50]!
        ..f32(transformShape, scaledRotated, TransformTable.scaleX, 2)
        ..f32(transformShape, scaledRotated, TransformTable.scaleY, 1)
        ..f32(transformShape, scaledRotated, TransformTable.rotateDeg, 90)
        ..f32(transformShape, scaledRotated, TransformTable.originX, 0)
        ..f32(transformShape, scaledRotated, TransformTable.originY, 0)
        ..f32(transformShape, parentGroup, TransformTable.translateX, 40)
        ..f32(transformShape, parentGroup, TransformTable.translateY, 50)
        ..f32(transformShape, nestedChild, TransformTable.scaleX, 2)
        ..f32(transformShape, nestedChild, TransformTable.scaleY, 2)
        ..f32(transformShape, singular, TransformTable.scaleX, 0);

      final tree = b.tree();
      // Translated hit test.
      expect(tree.deepestAt(const Offset(70, 20), (i) => i == moved), moved);
      expect(tree.deepestAt(const Offset(10, 10), (i) => i == moved), isNull);

      // S*R parity: both painted pixels AND deepestAt agree on [10..30] x [30..50].
      final px = await _paint(b);
      expect(pixelAt(px, 100, 15, 45), _red, reason: 'S*R paints at (15, 45)');
      expect(pixelAt(px, 100, 25, 65), _white, reason: 'old R*S bug would have painted down to y=70');
      expect(tree.deepestAt(const Offset(15, 45), (i) => i == scaledRotated), scaledRotated,
          reason: 'hit test matches S*R painted bounds');
      expect(tree.deepestAt(const Offset(25, 65), (i) => i == scaledRotated), isNull);

      // Nested parent translate(40,50) + child scale(2) around center (15,15) -> [45..65] x [55..75].
      expect(tree.deepestAt(const Offset(47, 57), (i) => i == nestedChild), nestedChild);
      expect(tree.deepestAt(const Offset(15, 15), (i) => i == nestedChild), isNull);

      // Singular transform never hits.
      expect(tree.deepestAt(const Offset(80, 80), (i) => i == singular), isNull);
    });

    test('skewX paints sheared pixels and deepestAt hit-tests match', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final skewed = b.node(const Rect.fromLTWH(30, 30, 40, 40), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, skewed, packRgba(255, 0, 0));
      b
        ..f32(transformShape, skewed, TransformTable.skewX, 45)
        ..f32(transformShape, skewed, TransformTable.originX, 0.5)
        ..f32(transformShape, skewed, TransformTable.originY, 0.5);

      final tree = b.tree();
      final px = await _paint(b);
      // At y=68 (dy=+18 from center 50), skewX(45°) shifts x by +18 -> [48..88], so (78, 68) is red and (34, 68) is white.
      expect(pixelAt(px, 100, 78, 68), _red, reason: 'skewX(45°) shifts bottom edge right to x=78');
      expect(pixelAt(px, 100, 34, 68), _white, reason: 'skewX(45°) vacates bottom-left (34, 68)');
      expect(tree.deepestAt(const Offset(78, 68), (i) => i == skewed), skewed,
          reason: 'hit test matches skewed bottom-right');
      expect(tree.deepestAt(const Offset(34, 68), (i) => i == skewed), isNull,
          reason: 'hit test misses vacated bottom-left');
      expect(nvTextDecorationStyle(NvTextDecorationStyle.double), TextDecorationStyle.double);
      expect(nvTextDecorationStyle(NvTextDecorationStyle.dotted), TextDecorationStyle.dotted);
      expect(nvTextDecorationStyle(NvTextDecorationStyle.dashed), TextDecorationStyle.dashed);
      expect(nvTextDecorationStyle(NvTextDecorationStyle.wavy), TextDecorationStyle.wavy);
    });
  });

  group('Keyboard event forwarding', () {
    testWidgets('NvCanvasView forwards KeyDown/KeyRepeat/KeyUp with W3C key, code, and modifiers', (tester) async {
      final b = SceneBuilder();
      b.node(const Rect.fromLTWH(0, 0, 200, 200));
      final controller = _KeyFakeController(b.build());
      addTearDown(controller.dispose);
      controller.setFocused(42);

      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(width: 200, height: 200, child: NvCanvasView(controller: controller, autofocus: true)),
      ));
      await tester.pump();

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.keyA);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.keyA);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.keyA);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);

      final aDown = controller.dispatched.firstWhere(
        (e) => e.interaction == NvInteractionEvent.keyDown && e.code == 'KeyA' && (e.modifiers & nvEventFlagModRepeat) == 0,
      );
      expect(aDown.nodeId, 42);
      expect(aDown.key.toLowerCase(), 'a');
      expect(aDown.modifiers & nvEventFlagModShift, isNot(0));

      final aRepeat = controller.dispatched.firstWhere(
        (e) => e.interaction == NvInteractionEvent.keyDown && e.code == 'KeyA' && (e.modifiers & nvEventFlagModRepeat) != 0,
      );
      expect(aRepeat.nodeId, 42);

      final aUp = controller.dispatched.firstWhere((e) => e.interaction == NvInteractionEvent.keyUp && e.code == 'KeyA');
      expect(aUp.nodeId, 42);
      expect(aUp.key, 'A', reason: 'KeyUp without character uses shifted keyLabel');

      final arrow = controller.dispatched.firstWhere((e) => e.key == 'ArrowDown');
      expect(arrow.code, 'ArrowDown');

      expect(controller.traverseCount, 1, reason: 'Tab still routes through focus traversal');
      expect(controller.dispatched.any((e) => e.key == 'Tab'), isFalse,
          reason: 'Tab KeyUp must not leak as orphan forwardKey after handled Tab traversal');
      expect(controller.dispatched.any((e) => e.key == closeKeyEscape), isTrue, reason: 'Escape routes through close key');

      // GoBack routes through forwardCloseKey (not forwardKey), with BrowserBack code.
      final focusWidget = tester.widget<Focus>(
        find.descendant(of: find.byType(NvCanvasView), matching: find.byType(Focus)).first,
      );
      focusWidget.onKeyEvent!(
        focusWidget.focusNode!,
        const KeyDownEvent(
          physicalKey: PhysicalKeyboardKey.browserBack,
          logicalKey: LogicalKeyboardKey.goBack,
          timeStamp: Duration.zero,
        ),
      );
      focusWidget.onKeyEvent!(
        focusWidget.focusNode!,
        const KeyUpEvent(
          physicalKey: PhysicalKeyboardKey.browserBack,
          logicalKey: LogicalKeyboardKey.goBack,
          timeStamp: Duration(milliseconds: 10),
        ),
      );
      await tester.pump();
      final goBackEvents = controller.dispatched.where((e) => e.key == closeKeyGoBack).toList();
      expect(goBackEvents.length, 2, reason: 'GoBack sends DOWN + UP through forwardCloseKey');
      expect(goBackEvents.every((e) => e.code == 'BrowserBack'), isTrue);
    });

    test('nvKeyFromFlutterEvent maps punctuation, numpad, CapsLock, and close keys without debugName', () {
      const cases = <(int, LogicalKeyboardKey, String, String)>[
        (0x00070028, LogicalKeyboardKey.enter, 'Enter', 'Enter'),
        (0x0007002D, LogicalKeyboardKey.minus, '-', 'Minus'),
        (0x00070036, LogicalKeyboardKey.comma, ',', 'Comma'),
        (0x00070038, LogicalKeyboardKey.slash, '/', 'Slash'),
        (0x00070039, LogicalKeyboardKey.capsLock, 'CapsLock', 'CapsLock'),
        (0x00070058, LogicalKeyboardKey.numpadEnter, 'Enter', 'NumpadEnter'),
        (0x0007005D, LogicalKeyboardKey.numpad5, '5', 'Numpad5'),
        (0x000C0224, LogicalKeyboardKey.goBack, closeKeyGoBack, 'BrowserBack'),
      ];
      for (final (usage, logical, wantKey, wantCode) in cases) {
        final ev = KeyDownEvent(
          physicalKey: PhysicalKeyboardKey(usage),
          logicalKey: logical,
          character: wantKey.length == 1 ? wantKey : null,
          timeStamp: Duration.zero,
        );
        final mapped = nvKeyFromFlutterEvent(ev);
        expect(mapped?.key, wantKey, reason: 'key for usage 0x${usage.toRadixString(16)}');
        expect(mapped?.code, wantCode, reason: 'code for usage 0x${usage.toRadixString(16)}');
      }
    });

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
      expect(s1.rect, const Rect.fromLTWH(50, 35, 80, 30), reason: 'pure ancestor translation shifts snapshot rect');
      expect(s1.transform, isNull);

      final s2 = capture.entries.firstWhere((e) => e.snapshot.nodeId == child2).snapshot;
      expect(s2.transform, isNotNull, reason: 'ancestor scale attaches affine transform to snapshot');
      expect(s2.transform!.a, closeTo(2.0, 1e-5));
      expect(s2.transform!.d, closeTo(2.0, 1e-5));
    });

    test('3D card flip perspective foreshortening, backface culling, and projective hit-testing', () async {
      Future<(int red, int blue, int leftH, int rightH, int? hitId, int frontId, int backId)> runFlip(
          double angle) async {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 200, 160));
        final stage = b.node(const Rect.fromLTWH(40, 30, 120, 100), parent: root);
        final card = b.node(const Rect.fromLTWH(40, 30, 120, 100), parent: stage);
        final front = b.node(const Rect.fromLTWH(40, 30, 120, 100), parent: card);
        final back = b.node(const Rect.fromLTWH(40, 30, 120, 100), parent: card);
        _fill(b, root, packRgba(255, 255, 255));
        _fill(b, front, packRgba(220, 30, 30));
        _fill(b, back, packRgba(30, 80, 220));
        b
          ..f32(transformShape, stage, TransformTable.perspective, 400)
          ..f32(transformShape, card, TransformTable.rotateY, angle)
          ..bits(transformShape, card, TransformTable.transformStyle, NvTransformStyle.preserve3d)
          ..bits(transformShape, front, TransformTable.backfaceVisibility, NvBackfaceVisibility.hidden)
          ..f32(transformShape, back, TransformTable.rotateY, 180)
          ..bits(transformShape, back, TransformTable.backfaceVisibility, NvBackfaceVisibility.hidden);
        final px = await _paint(b, width: 200, height: 160);
        var red = 0, blue = 0, leftH = 0, rightH = 0;
        for (var y = 0; y < 160; y++) {
          for (var x = 0; x < 200; x++) {
            final p = pixelAt(px, 200, x, y);
            final isRed = p.$1 > 180 && p.$2 < 80 && p.$3 < 80;
            final isBlue = p.$3 > 180 && p.$1 < 80 && p.$2 < 120;
            if (isRed) red++;
            if (isBlue) blue++;
            if (x == 65 && (isRed || isBlue)) leftH++;
            if (x == 135 && (isRed || isBlue)) rightH++;
          }
        }
        final tree = b.tree();
        final hitIdx = tree.deepestAt(const Offset(100, 80), (idx) => idx == front || idx == back);
        return (red, blue, leftH, rightH, hitIdx, front, back);
      }

      final at0 = await runFlip(0);
      expect(at0.$1 > 2000 && at0.$2 == 0, isTrue, reason: '0deg shows front only: $at0');
      expect(at0.$5, at0.$6, reason: '0deg hit-tests front face');

      final at45 = await runFlip(45);
      expect(at45.$1 > 2000 && at45.$2 == 0, isTrue, reason: '45deg shows front only: $at45');
      expect(at45.$3 > at45.$4 + 10, isTrue, reason: '45deg perspective foreshortens left > right: $at45');
      expect(at45.$5, at45.$6, reason: '45deg hit-tests front face');

      final at180 = await runFlip(180);
      expect(at180.$2 > 2000 && at180.$1 == 0, isTrue, reason: '180deg shows back only: $at180');
      expect(at180.$5, at180.$7, reason: '180deg hit-tests back face (front culled)');
    });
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
