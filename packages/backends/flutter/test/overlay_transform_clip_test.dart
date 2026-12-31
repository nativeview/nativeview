import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/support.dart';

final class _FakeOverlayController extends ChangeNotifier implements NvCanvasController {
  _FakeOverlayController(this._scene);
  final SceneReader _scene;
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  @override bool get isDisposed => _disposed;
  @override bool get isAbsorbingFrame => false;
  @override bool get isPairConnected => false;
  @override bool get dispatchIsSynchronous => true;
  @override ValueListenable<int> get closeRequestTarget => _close;
  @override final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override ValueListenable<int> get focusedNode => _focused;
  @override int get focusedNodeId => _focused.value;
  @override String? get defaultFontFamily => null;
  @override NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  @override T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override void dispatch(List<RuntimeEvent> events) {}
  @override int dispatchPointer(RuntimeEvent sample) => 0;
  @override bool tick([double dtSeconds = 0]) => false;
  @override bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) => false;
  @override void reportFocus(int nodeId, {required bool focused}) {}
  @override void setViewport(Size size, double devicePixelRatio) {}
  @override void setGestureSettings({required double touchSlop}) {}
  @override void setReducedMotion(bool reduced) {}
  @override int? pressHit(Offset point) => 0;
  @override void focusOnPress(int hit) {}
  @override int? scrollableAt(Offset point) => null;
  @override bool isBlockedByModalBackdrop(Offset point) => false;
  @override bool traverseFocus({required bool reverse, int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView}) => false;
  @override bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override bool isKeyDefaultPrevented(int disposition) => false;
  @override int forwardKeyDisposition(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) => nvInputDispositionPassThrough;
  @override bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override void dispose() { _disposed = true; _close.dispose(); _focused.dispose(); interceptsBack.dispose(); super.dispose(); }
  @override dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

final class _FakeOverlaySnap extends NvOverlayNodeSnapshot {
  const _FakeOverlaySnap({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
  });

  @override
  bool operator ==(Object other) =>
      other is _FakeOverlaySnap &&
      nodeId == other.nodeId &&
      rect == other.rect &&
      visible == other.visible &&
      disabled == other.disabled &&
      zOrder == other.zOrder &&
      clipRect == other.clipRect &&
      transform == other.transform;

  @override
  int get hashCode => Object.hash(nodeId, rect, visible, disabled, zOrder, clipRect, transform);
}

final class _FakeControlOverlay extends NvTableOverlay<_FakeOverlaySnap> {
  _FakeControlOverlay(this.tableKey, this.onTap);

  @override
  final Key64 tableKey;
  final VoidCallback onTap;

  @override
  bool ownsNativePointer(_FakeOverlaySnap snapshot) => true;

  @override
  _FakeOverlaySnap? capture(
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
      _FakeOverlaySnap(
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
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _FakeOverlaySnap snapshot) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: const ColoredBox(color: Color(0xFF00AA00)),
      );
}

void main() {
  final fakeKey = Key64.of('nv.test.overlay_clip');
  final fakeShape = TableShape(fakeKey, 1, true, const <int>[0]);

  test('captureTableOverlays captures transformed top-layer occluder geometry and skips culled/singular layers', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
    final ctrl = b.node(const Rect.fromLTWH(20, 20, 100, 100), parent: root);
    b.attach(fakeShape, ctrl);

    // Rotated 45deg top layer centered at (70, 70): diamond spanning ~[41.7, 98.3].
    final topRot = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
    b.attach(overlayShape, topRot);
    b.f32(transformShape, topRot, TransformTable.rotateDeg, 45.0);
    b.overlay(topRot, const Rect.fromLTWH(50, 50, 40, 40));

    // Singular zero-scaled top layer must NOT produce an occluder.
    final topZero = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
    b.attach(overlayShape, topZero);
    b.f32(transformShape, topZero, TransformTable.scaleX, 0.0);
    b.overlay(topZero, const Rect.fromLTWH(50, 50, 40, 40));

    // Backface-culled 3D top layer must NOT produce an occluder.
    final topBack = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
    b.attach(overlayShape, topBack);
    b.f32(transformShape, topBack, TransformTable.rotateY, 180.0);
    b.bits(transformShape, topBack, TransformTable.backfaceVisibility, NvBackfaceVisibility.hidden);
    b.overlay(topBack, const Rect.fromLTWH(50, 50, 40, 40));

    // Steeply tilted 3D top layer crossing behind the near plane (`w <= 0` on one edge):
    // Sutherland-Hodgman clips against `w > eps` instead of dropping the whole occluder.
    final topNear = b.node(const Rect.fromLTWH(0, 0, 80, 40), parent: root);
    b.attach(overlayShape, topNear);
    b.f32(transformShape, topNear, TransformTable.perspective, 30.0);
    b.f32(transformShape, topNear, TransformTable.rotateY, 70.0);
    b.overlay(topNear, const Rect.fromLTWH(20, 40, 80, 40));

    final cap = captureTableOverlays(b.tree(), [_FakeControlOverlay(fakeKey, () {})]);
    expect(cap.entries, hasLength(1));
    final occs = cap.entries.single.occluders;
    expect(occs, hasLength(2));
    final path = occs.first.toSurfacePath();
    // Center of rotated square is inside.
    expect(path.contains(const Offset(70, 70)), isTrue);
    // Rotated tip at (70, 70 - 20*sqrt(2)) ~= (70, 41.7) -> (70, 44) is INSIDE rotated diamond,
    // even though untransformed rect top was y = 50!
    expect(path.contains(const Offset(70, 44)), isTrue);
    // Original top-left corner (51, 51) is OUTSIDE the 45deg rotated diamond!
    expect(path.contains(const Offset(51, 51)), isFalse);
    expect(occs[1].clippedPolygon, isNotNull);
    expect(occs[1].toSurfacePath().contains(const Offset(55, 60)), isTrue);
  });

  testWidgets('untransformed and transformed overlays clip hits against rotated and scaled drawn top layers',
      (tester) async {
    var taps = 0;
    final overlay = _FakeControlOverlay(fakeKey, () => taps++);

    // Case 1: Untransformed overlay (20..120, 20..120) under a 45deg rotated + 2x scaled top layer
    // at (50, 50, 40, 40) (center 70, 70).
    // Rotated 45deg + scale(2) diamond has half-diagonal 20*2*sqrt(2) ~= 56.57 along axes:
    // (70, 30) is INSIDE the transformed top layer (outside untransformed 50..90!),
    // while (25, 25) is OUTSIDE the diamond (overlay remains hittable!).
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 200, 200));
    final c1 = b1.node(const Rect.fromLTWH(20, 20, 100, 100), parent: r1);
    b1.attach(fakeShape, c1);
    final t1 = b1.node(const Rect.fromLTWH(0, 0, 40, 40), parent: r1);
    b1.attach(overlayShape, t1);
    b1.bits(visualShape, t1, VisualTable.background, packRgba(220, 38, 38));
    b1.f32(transformShape, t1, TransformTable.rotateDeg, 45.0);
    b1.f32(transformShape, t1, TransformTable.scaleX, 2.0);
    b1.f32(transformShape, t1, TransformTable.scaleY, 2.0);
    b1.overlay(t1, const Rect.fromLTWH(50, 50, 40, 40));

    final ctrl1 = _FakeOverlayController(b1.build());
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 200,
            height: 200,
            child: NvCanvasView(controller: ctrl1, overlays: [overlay]),
          ),
        ),
      ),
    );
    // Tap at (70, 30): covered by rotated+scaled top layer -> clipped out of overlay widget!
    await tester.tapAt(const Offset(70, 30));
    await tester.pump();
    expect(taps, 0);
    // Tap at (25, 25): outside rotated+scaled diamond -> reaches overlay widget!
    await tester.tapAt(const Offset(25, 25));
    await tester.pump();
    expect(taps, 1);

    // Case 2: Transformed overlay (rotated 90deg about center (70, 70), rect 40..100 x 20..120 ->
    // painted 20..120 x 40..100) under a rotated 45deg top layer at (50, 50, 40, 40).
    taps = 0;
    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 200, 200));
    final c2 = b2.node(const Rect.fromLTWH(40, 20, 60, 100), parent: r2);
    b2.attach(fakeShape, c2);
    b2.f32(transformShape, c2, TransformTable.rotateDeg, 90.0);
    final t2 = b2.node(const Rect.fromLTWH(0, 0, 40, 40), parent: r2);
    b2.attach(overlayShape, t2);
    b2.bits(visualShape, t2, VisualTable.background, packRgba(37, 99, 235));
    b2.f32(transformShape, t2, TransformTable.rotateDeg, 45.0);
    b2.overlay(t2, const Rect.fromLTWH(50, 50, 40, 40));

    final ctrl2 = _FakeOverlayController(b2.build());
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 200,
            height: 200,
            child: NvCanvasView(controller: ctrl2, overlays: [overlay]),
          ),
        ),
      ),
    );
    // Center (70, 70) is covered by the rotated top layer -> clipped out of transformed overlay!
    await tester.tapAt(const Offset(70, 70));
    await tester.pump();
    expect(taps, 0);
    // Painted left wing of rotated overlay (30, 70) is outside the diamond -> reaches overlay!
    await tester.tapAt(const Offset(30, 70));
    await tester.pump();
    expect(taps, 1);
  });
}
