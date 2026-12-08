import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final Key64 _kNativePtrTable = Key64.of('nv.test.native_ptr');

final class _TestNativePtrSnapshot extends NvOverlayNodeSnapshot {
  const _TestNativePtrSnapshot({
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
      other is _TestNativePtrSnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.disabled == disabled &&
      other.visible == visible;

  @override
  int get hashCode => Object.hash(nodeId, rect, disabled, visible);
}

final class _TestNativePtrOverlay extends NvTableOverlay<_TestNativePtrSnapshot> {
  const _TestNativePtrOverlay({this.ownPointer = true, this.passThroughWidget = false});

  final bool ownPointer;
  final bool passThroughWidget;

  @override
  Key64 get tableKey => _kNativePtrTable;

  @override
  bool ownsNativePointer(_TestNativePtrSnapshot snapshot) => ownPointer && snapshot.visible && !snapshot.disabled;

  @override
  _TestNativePtrSnapshot? capture(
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
      _TestNativePtrSnapshot(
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
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _TestNativePtrSnapshot snapshot) {
    // When `passThroughWidget` is true, clicks fall through to `RenderNvCanvas` directly so we
    // test `RenderNvCanvas._shouldYieldNativePointer`; when false, the widget itself absorbs taps
    // so we test the mounted-widget light-dismiss path.
    return passThroughWidget
        ? const IgnorePointer(child: SizedBox.expand())
        : const SizedBox.expand(child: ColoredBox(color: Color(0x220000FF)));
  }
}

final class _FakePointerController extends ChangeNotifier implements NvCanvasController {
  _FakePointerController(this._scene, {required this.hitResolver});

  SceneReader _scene;
  final int Function(Offset point) hitResolver;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final List<RuntimeEvent> rawPointers = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);

  @override
  bool get isDisposed => false;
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
  int? pressHit(Offset point) => hitResolver(point);
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  int dispatchPointer(RuntimeEvent sample) {
    rawPointers.add(sample);
    return 0;
  }

  @override
  void setViewport(Size size, double dpr) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

SceneReader _buildScene({bool withPopover = false, bool withModal = false, bool controlDisabled = false}) {
  final tableShape = TableShape(_kNativePtrTable, 1, true, const <int>[0]);
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 400, 200));
  final ctrl = b.node(const Rect.fromLTWH(20, 20, 120, 36), parent: root);
  b.attach(tableShape, ctrl);
  if (controlDisabled) b.bits(interactionShape, ctrl, InteractionTable.disabled, 1);

  if (withPopover || withModal) {
    final overlayNode = b.node(const Rect.fromLTWH(200, 20, 140, 80), parent: root);
    final flags = withModal
        ? (nvOverlayFlagModal | nvOverlayFlagBackdropScrim)
        : nvOverlayFlagLightDismiss;
    b.overlay(
      overlayNode,
      const Rect.fromLTWH(200, 20, 140, 80),
      flags: flags,
      layer: withModal ? nvOverlayLayerModal : nvOverlayLayerPopover,
    );
    if (withModal) b.topmostModal = overlayNode;
  }
  return b.build();
}

void main() {
  testWidgets('ownsNativePointer suppresses fallback pointerRaw DOWN on enabled control', (tester) async {
    final scene = _buildScene();
    final ctrlId = scene.nodeId(2);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400,
        height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true),
          ],
        ),
      ),
    ));

    // Tap directly over the ownsNativePointer control: raw pointerDown MUST be suppressed.
    await tester.tapAt(const Offset(60, 38));
    await tester.pump();
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isEmpty);

    // Tap empty canvas outside control: raw pointerDown MUST flow normally.
    await tester.tapAt(const Offset(260, 140));
    await tester.pump();
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isNotEmpty);
  });

  testWidgets('ownsNativePointer yields raw pointerDown while still light-dismissing non-modal popover', (tester) async {
    final scene = _buildScene(withPopover: true);
    final ctrlId = scene.nodeId(2);
    final popId = scene.nodeId(3);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400,
        height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true),
          ],
        ),
      ),
    ));

    await tester.tapAt(const Offset(60, 38));
    await tester.pump();

    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isEmpty);
    expect(
      c.dispatched.any((e) => e.nodeId == popId && e.name == 'close' && (e.flags & nvEventFlagNoBubble) != 0),
      isTrue,
      reason: 'non-modal light-dismiss popover must still receive close on outside tap over native pointer control',
    );
  });

  testWidgets('mounted ownsNativePointer widget light-dismisses non-modal popover when widget absorbs tap', (tester) async {
    final scene = _buildScene(withPopover: true);
    final ctrlId = scene.nodeId(2);
    final popId = scene.nodeId(3);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400,
        height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: false),
          ],
        ),
      ),
    ));

    await tester.tapAt(const Offset(60, 38));
    await tester.pump();

    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isEmpty);
    expect(
      c.dispatched.any((e) => e.nodeId == popId && e.name == 'close' && (e.flags & nvEventFlagNoBubble) != 0),
      isTrue,
    );
  });

  testWidgets('modal barrier is preserved when tapping outside modal over background ownsNativePointer control', (tester) async {
    final scene = _buildScene(withModal: true);
    final ctrlId = scene.nodeId(2);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400,
        height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true),
          ],
        ),
      ),
    ));

    await tester.tapAt(const Offset(60, 38));
    await tester.pump();

    // Modal is open: background overlay is NOT mounted (`nativePointerNodeIds` empty) and core
    // receives the pointerDown so the modal barrier swallows it cleanly without dispatching close.
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isNotEmpty);
    expect(c.dispatched.where((e) => e.name == 'close'), isEmpty);
  });
}
