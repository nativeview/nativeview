import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final Key64 _kNativePtrTable = Key64.of('nv.test.native_ptr');
final Key64 _kFocusOverlayTable = Key64.of('nv.test.focus_overlay');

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
      other.visible == visible &&
      other.transform == transform;

  @override
  int get hashCode => Object.hash(nodeId, rect, disabled, visible, transform);
}

final class _TestNativePtrOverlay extends NvTableOverlay<_TestNativePtrSnapshot> {
  const _TestNativePtrOverlay({this.ownPointer = true, this.passThroughWidget = false, this.forcedTransform});

  final bool ownPointer;
  final bool passThroughWidget;
  final NvAffine2D? forcedTransform;

  @override
  Key64 get tableKey => _kNativePtrTable;

  @override
  bool ownsNativePointer(_TestNativePtrSnapshot snapshot) => ownPointer && snapshot.visible && !snapshot.disabled;

  @override
  _TestNativePtrSnapshot? capture(
    NvSceneTree tree, TableReader table, int row, int index, Rect visualRect, NvTextStyle textStyle, {
    required bool visible, required bool disabled, required int zOrder,
    Rect? clipRect, NvAffine2D? transform, NvSceneResources? resources,
  }) =>
      _TestNativePtrSnapshot(
        nodeId: tree.s.nodeId(index),
        rect: visualRect,
        textStyle: textStyle,
        visible: visible,
        disabled: disabled,
        zOrder: zOrder,
        clipRect: clipRect,
        transform: forcedTransform ?? transform,
      );

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _TestNativePtrSnapshot snapshot) {
    return passThroughWidget
        ? const IgnorePointer(child: SizedBox.expand())
        : const SizedBox.expand(child: ColoredBox(color: Color(0x220000FF)));
  }
}

final class _TestFocusOverlay extends NvTableOverlay<_TestNativePtrSnapshot> {
  const _TestFocusOverlay(this.focusNode);
  final FocusNode focusNode;

  @override
  Key64 get tableKey => _kFocusOverlayTable;
  @override
  bool get ownsKeyboardFocus => true;

  @override
  _TestNativePtrSnapshot? capture(
    NvSceneTree tree, TableReader table, int row, int index, Rect visualRect, NvTextStyle textStyle, {
    required bool visible, required bool disabled, required int zOrder,
    Rect? clipRect, NvAffine2D? transform, NvSceneResources? resources,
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
  Widget buildOverlay(BuildContext context, NvCanvasController controller, _TestNativePtrSnapshot snapshot) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () {},
        child: Focus(focusNode: focusNode, child: const SizedBox.expand()),
      );
}

final class _FakePointerController extends ChangeNotifier implements NvCanvasController {
  _FakePointerController(this._scene, {required this.hitResolver, this.onTraverseFocus});

  final SceneReader _scene;
  final int Function(Offset point) hitResolver;
  final bool Function({required bool reverse, required int flags})? onTraverseFocus;
  final List<Offset> hitQueries = <Offset>[];
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final List<RuntimeEvent> rawPointers = <RuntimeEvent>[];
  /// What the core answers to every raw pointer sample.
  int outcome = 0;
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);

  void setFocused(int id) => _focused.value = id;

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
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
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
  int? pressHit(Offset point) {
    hitQueries.add(point);
    return hitResolver(point);
  }
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  int dispatchPointer(RuntimeEvent sample) {
    rawPointers.add(sample);
    return outcome;
  }
  @override
  bool tick([double dtSeconds = 0]) => false;
  @override
  bool traverseFocus({bool reverse = false, int flags = 0}) =>
      onTraverseFocus?.call(reverse: reverse, flags: flags) ?? false;
  @override
  void setViewport(Size size, double dpr) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  void focusOnPress(int hit) => _focused.value = hit;
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;
  @override
  int forwardKeyDisposition(String key, String code,
      {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) =>
      nvInputDispositionPassThrough;
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

SceneReader _buildScene({
  bool withPopover = false,
  bool withModal = false,
  bool setTopmostModal = true,
  bool controlDisabled = false,
  bool withFocusOverlay = false,
}) {
  final tableShape = TableShape(_kNativePtrTable, 1, true, const <int>[0]);
  final focusShape = TableShape(_kFocusOverlayTable, 1, true, const <int>[0]);
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 400, 200));
  final ctrl = b.node(const Rect.fromLTWH(20, 20, 120, 36), parent: root);
  b.attach(tableShape, ctrl);
  if (controlDisabled) b.bits(interactionShape, ctrl, InteractionTable.disabled, 1);

  if (withFocusOverlay) {
    final input = b.node(const Rect.fromLTWH(20, 20, 120, 36), parent: root);
    b.attach(focusShape, input);
  }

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
    if (withModal && setTopmostModal) b.topmostModal = overlayNode;
  }
  return b.build();
}

List<RuntimeEvent> _closeEvents(List<RuntimeEvent> events, int targetId) => events
    .where((e) => e.nodeId == targetId && e.name == 'close' && (e.flags & nvEventFlagNoBubble) != 0)
    .toList();

final class _DirectCanvasWidget extends LeafRenderObjectWidget {
  const _DirectCanvasWidget({required this.controller, this.nativePointerOverlayNodes});
  final NvCanvasController controller;
  final Set<int>? nativePointerOverlayNodes;

  @override
  RenderNvCanvas createRenderObject(BuildContext context) =>
      RenderNvCanvas(controller: controller, nativePointerOverlayNodes: nativePointerOverlayNodes);

  @override
  void updateRenderObject(BuildContext context, RenderNvCanvas renderObject) {
    renderObject
      ..controller = controller
      ..nativePointerOverlayNodes = nativePointerOverlayNodes;
  }
}

void main() {
  testWidgets('ownsNativePointer suppresses fallback pointerRaw DOWN on enabled control but not when disabled', (tester) async {
    final scene = _buildScene();
    final ctrlId = scene.nodeId(2);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400, height: 200,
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

    await tester.tapAt(const Offset(260, 140));
    await tester.pump();
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isNotEmpty);

    // Disabled control must NOT own native pointer -> raw pointerDown reaches canvas.
    final disabledScene = _buildScene(controlDisabled: true);
    final disabledCtrlId = disabledScene.nodeId(2);
    final cDisabled = _FakePointerController(disabledScene, hitResolver: (p) => p.dx < 150 ? disabledCtrlId : 0);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400, height: 200,
        child: NvCanvasView(
          controller: cDisabled,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true),
          ],
        ),
      ),
    ));
    await tester.tapAt(const Offset(60, 38));
    await tester.pump();
    expect(cDisabled.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isNotEmpty);
  });

  testWidgets('pass-through ownsNativePointer yields raw pointerDown and dispatches strictly ONE light-dismiss close', (tester) async {
    final scene = _buildScene(withPopover: true);
    final ctrlId = scene.nodeId(2);
    final popId = scene.nodeId(3);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400, height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true),
          ],
        ),
      ),
    ));

    // Secondary button must NOT light-dismiss.
    await tester.tapAt(const Offset(60, 38), buttons: kSecondaryMouseButton);
    await tester.pump();
    expect(_closeEvents(c.dispatched, popId), isEmpty);

    // Primary button must yield raw pointerDown and dispatch strictly ONE close event (zero duplicates).
    c.rawPointers.clear();
    await tester.tapAt(const Offset(60, 38));
    await tester.pump();
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isEmpty);
    expect(_closeEvents(c.dispatched, popId).length, 1);
  });

  testWidgets('opaque overlays (both ownsNativePointer and non-ownsNativePointer) light-dismiss popover strictly once', (tester) async {
    for (final ownPointer in <bool>[true, false]) {
      final scene = _buildScene(withPopover: true);
      final ctrlId = scene.nodeId(2);
      final popId = scene.nodeId(3);
      final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 400, height: 200,
          child: NvCanvasView(
            controller: c,
            overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
              _TestNativePtrOverlay(ownPointer: ownPointer, passThroughWidget: false),
            ],
          ),
        ),
      ));

      await tester.tapAt(const Offset(60, 38));
      await tester.pump();
      expect(_closeEvents(c.dispatched, popId).length, 1,
          reason: 'opaque overlay (ownPointer=$ownPointer) must dispatch strictly 1 light-dismiss close');
    }
  });

  for (final (what, overlay) in const <(String, _TestNativePtrOverlay)>[
    ('a widget', _TestNativePtrOverlay(ownPointer: false)),
    ('a native control', _TestNativePtrOverlay(ownPointer: true)),
    ('a widget that lets pointers through', _TestNativePtrOverlay(ownPointer: false, passThroughWidget: true)),
    ('a native control that lets pointers through', _TestNativePtrOverlay(ownPointer: true, passThroughWidget: true)),
  ]) {
    testWidgets('a press on $what moves the focus as one on the canvas does', (tester) async {
      const at = Offset(60, 38), editing = 77;
      final scene = _buildScene();
      final control = scene.nodeId(2);
      final c = _FakePointerController(scene, hitResolver: (_) => control)..setFocused(editing);
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(width: 400, height: 200, child: NvCanvasView(controller: c, overlays: [overlay])),
      ));

      final drag = await tester.startGesture(at);
      expect(c.focusedNodeId, editing, reason: 'a finger that went down');
      await drag.moveBy(const Offset(0, 40));
      await drag.up();
      expect(c.focusedNodeId, editing, reason: 'a drag');
      await tester.tapAt(at);
      expect(c.focusedNodeId, control, reason: 'a tap');

      c.setFocused(editing);
      final other = await tester.startGesture(at, kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
      await other.up();
      expect(c.focusedNodeId, editing, reason: 'the secondary button of a mouse');
      final press = await tester.startGesture(at, kind: PointerDeviceKind.mouse);
      expect(c.focusedNodeId, control, reason: 'a mouse on the way down');
      await press.up();

      c
        ..setFocused(editing)
        ..rawPointers.clear()
        ..outcome = nvPointerOutcomeConsumed;
      final taken = await tester.startGesture(at, kind: PointerDeviceKind.mouse);
      await taken.up();
      final appHeard = c.rawPointers.isNotEmpty;
      expect(appHeard, overlay.passThroughWidget && !overlay.ownPointer);
      expect(c.focusedNodeId, appHeard ? editing : control, reason: 'an app that takes the press keeps the focus');
    });
  }

  testWidgets('a tap where nothing is takes the keyboard from a field', (tester) async {
    final scene = _buildScene(withFocusOverlay: true);
    final input = scene.nodeId(3);
    final inputFocus = FocusNode();
    addTearDown(inputFocus.dispose);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? input : 0)..setFocused(input);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(width: 400, height: 200, child: NvCanvasView(controller: c, overlays: [_TestFocusOverlay(inputFocus)])),
    ));
    inputFocus.requestFocus();
    await tester.pump();
    expect(inputFocus.hasPrimaryFocus, isTrue);
    await tester.tapAt(const Offset(300, 150));
    await tester.pump();
    expect(c.focusedNodeId, 0);
    expect(inputFocus.hasFocus, isFalse);
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'NvCanvasView', reason: 'keys still reach the app');
  });

  testWidgets('modal barrier blocks ownsNativePointer yield via OverlaySlab.pressOutcome', (tester) async {
    final scene = _buildScene(withModal: true, setTopmostModal: true);
    final ctrlId = scene.nodeId(2);
    final c = _FakePointerController(scene, hitResolver: (p) => p.dx < 150 ? ctrlId : 0);

    // Mount RenderNvCanvas directly with ctrlId in nativePointerOverlayNodes while a modal is open
    // so _shouldYieldNativePointer directly exercises the OverlayPressKind.blockedByModal branch.
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400, height: 200,
        child: _DirectCanvasWidget(controller: c, nativePointerOverlayNodes: <int>{ctrlId}),
      ),
    ));

    await tester.tapAt(const Offset(60, 38));
    await tester.pump();
    expect(c.rawPointers.where((e) => e.event == NvInteractionEvent.pointerDown.code), isNotEmpty,
        reason: 'modal barrier must stop ownsNativePointer yield so core handles modal press');
    expect(c.dispatched.where((e) => e.name == 'close'), isEmpty);
  });

  testWidgets('transformed overlay Listener converts pointer via surface globalToLocal', (tester) async {
    final scene = _buildScene(withPopover: true);
    final ctrlId = scene.nodeId(2);
    final popId = scene.nodeId(3);
    // Translated by +100 X so overlay renders at x=[120..240]; hitResolver only accepts x >= 120.
    final c = _FakePointerController(scene, hitResolver: (p) => (p.dx >= 120 && p.dx <= 240) ? ctrlId : 0);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 400, height: 200,
          child: NvCanvasView(
            controller: c,
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
              _TestNativePtrOverlay(
                ownPointer: true,
                passThroughWidget: false,
                forcedTransform: (a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 100.0, ty: 0.0),
              ),
            ],
          ),
        ),
      ),
    ));

    await tester.tapAt(const Offset(160, 38));
    await tester.pump();
    expect(c.hitQueries.any((p) => (p.dx - 160).abs() < 1.0 && (p.dy - 38).abs() < 1.0), isTrue);
    expect(_closeEvents(c.dispatched, popId).length, 1);
  });

  testWidgets('Tab exit past last focus-owning overlay (target == 0) advances focus outside NvCanvasView', (tester) async {
    final scene = _buildScene(withFocusOverlay: true);
    final focusNodeId = scene.nodeId(3);
    final overlayFocus = FocusNode(debugLabel: 'overlayInput');
    final outsideFocus = FocusNode(debugLabel: 'outsideSibling');
    addTearDown(() {
      overlayFocus.dispose();
      outsideFocus.dispose();
    });

    late final _FakePointerController c;
    c = _FakePointerController(
      scene,
      hitResolver: (_) => focusNodeId,
      onTraverseFocus: ({required reverse, required flags}) {
        // Simulate NO_WRAP exiting past the last focusable node: runtime clears focusedNodeId to 0.
        c.setFocused(0);
        return false;
      },
    );
    c.setFocused(focusNodeId);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Shortcuts(
        shortcuts: const <ShortcutActivator, Intent>{
          SingleActivator(LogicalKeyboardKey.tab): NextFocusIntent(),
        },
        child: Actions(
          actions: <Type, Action<Intent>>{NextFocusIntent: NextFocusAction()},
          child: FocusTraversalGroup(
            child: Column(
              children: <Widget>[
                SizedBox(
                  width: 400, height: 200,
                  child: NvCanvasView(
                    controller: c,
                    overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[_TestFocusOverlay(overlayFocus)],
                  ),
                ),
                Focus(focusNode: outsideFocus, child: const SizedBox(width: 40, height: 20)),
              ],
            ),
          ),
        ),
      ),
    ));

    overlayFocus.requestFocus();
    await tester.pump();
    expect(overlayFocus.hasPrimaryFocus, isTrue);

    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    expect(c.focusedNodeId, 0);
    expect(outsideFocus.hasPrimaryFocus, isTrue,
        reason: 'Tab exit at target == 0 must advance focus to the sibling outside NvCanvasView');
  });

  testWidgets('pass-through overlay over underlying focus-owning overlay never steals its primary focus', (tester) async {
    final scene = _buildScene(withFocusOverlay: true);
    final inputId = scene.nodeId(3);
    final inputFocus = FocusNode(debugLabel: 'underlyingInput');
    addTearDown(inputFocus.dispose);

    // pressHit returns underlying inputId (not ctrlId), matching a pointerEventsNone overlay over TextInput.
    final c = _FakePointerController(scene, hitResolver: (_) => inputId);
    c.setFocused(inputId);

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400, height: 200,
        child: NvCanvasView(
          controller: c,
          overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
            _TestFocusOverlay(inputFocus),
            const _TestNativePtrOverlay(ownPointer: false, passThroughWidget: true),
          ],
        ),
      ),
    ));

    inputFocus.requestFocus();
    await tester.pump();
    expect(inputFocus.hasPrimaryFocus, isTrue);

    await tester.tapAt(const Offset(60, 38));
    await tester.pump();
    expect(inputFocus.hasPrimaryFocus, isTrue,
        reason: 'non-hit pass-through overlay must not steal primary focus from underlying TextInput');
  });

  testWidgets('a trackpad pan/zoom becomes raw magnify / rotate samples at the focal point', (tester) async {
    final c = _FakePointerController(_buildScene(), hitResolver: (_) => 0);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(width: 400, height: 200, child: NvCanvasView(controller: c)),
    ));
    final gesture = await tester.createGesture(kind: PointerDeviceKind.trackpad);
    await gesture.panZoomStart(const Offset(100, 50));
    await gesture.panZoomUpdate(const Offset(100, 50), pan: const Offset(0, 10));  // a scroll: no sample
    await gesture.panZoomUpdate(const Offset(100, 50), scale: 1.5);
    await gesture.panZoomUpdate(const Offset(100, 50), scale: 3, rotation: 0.25);
    await gesture.panZoomEnd();
    await tester.pump();
    final samples = c.rawPointers
        .where((e) => e.interaction == NvInteractionEvent.magnify || e.interaction == NvInteractionEvent.rotate)
        .map((e) => (e.interaction, e.trackpadPhase, e.delta, e.x, e.y))
        .toList();
    expect(samples, [
      (NvInteractionEvent.magnify, NvTrackpadPhase.began, 1.5, 100, 50),
      (NvInteractionEvent.magnify, NvTrackpadPhase.changed, 2, 100, 50),
      (NvInteractionEvent.rotate, NvTrackpadPhase.began, 0.25, 100, 50),
      (NvInteractionEvent.magnify, NvTrackpadPhase.ended, 1, 100, 50),
      (NvInteractionEvent.rotate, NvTrackpadPhase.ended, 0, 100, 50),
    ]);
  });

  testWidgets('swapping the controller cancels an open trackpad pinch on the old one', (tester) async {
    final first = _FakePointerController(_buildScene(), hitResolver: (_) => 0);
    final second = _FakePointerController(_buildScene(), hitResolver: (_) => 0);
    Widget canvas(NvCanvasController c) => Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(width: 400, height: 200, child: NvCanvasView(controller: c)),
        );
    await tester.pumpWidget(canvas(first));
    final gesture = await tester.createGesture(kind: PointerDeviceKind.trackpad);
    await gesture.panZoomStart(const Offset(30, 40));
    await gesture.panZoomUpdate(const Offset(30, 40), scale: 2);
    await tester.pumpWidget(canvas(second));
    final trackpad = first.rawPointers.where((e) => e.interaction == NvInteractionEvent.magnify).toList();
    expect(trackpad.map((e) => (e.trackpadPhase, e.delta, e.x, e.y)), [
      (NvTrackpadPhase.began, 2.0, 30.0, 40.0),
      (NvTrackpadPhase.cancelled, 1.0, 30.0, 40.0),
    ]);
    await gesture.panZoomUpdate(const Offset(30, 40), scale: 3);
    await gesture.panZoomEnd();
    expect(second.rawPointers.where((e) => e.interaction == NvInteractionEvent.magnify), isEmpty,
        reason: 'the stream died with the old controller');
  });
}
