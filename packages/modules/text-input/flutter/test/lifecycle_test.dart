import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';

final _textInputShape = TableShape(
  TextInputTable.key,
  TextInputTable.words,
  !TextInputTable.dense,
  TextInputTable.defaults,
);

final class _FakeController extends ChangeNotifier implements NvCanvasController {
  _FakeController(this._scene, {this.synchronous = true});

  SceneReader _scene;
  bool synchronous;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  void Function(List<RuntimeEvent>)? onDispatch;
  void Function()? onPress;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void publish(SceneReader next) {
    _scene = next;
    _closeTarget.value = next.facts.closeTarget;
    notifyListeners();
  }

  void setFocusedNodeForTest(int nodeId) {
    _focused.value = nodeId;
  }

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => !synchronous;
  @override
  bool get dispatchIsSynchronous => synchronous;
  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;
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
  void dispatch(List<RuntimeEvent> events) {
    dispatched.addAll(events);
    onDispatch?.call(events);
  }
  @override
  bool tick([double dtSeconds = 0]) => false;
  @override
  void reportFocus(int nodeId, {required bool focused}) {
    if (focused) {
      _focused.value = nodeId;
    } else if (_focused.value == nodeId) {
      _focused.value = 0;
    }
    dispatch(<RuntimeEvent>[RuntimeEvent.focus(nodeId, focused: focused)]);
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
  int dispatchPointer(RuntimeEvent event) => 0;
  @override
  void focusOnPress(int hit) => onPress?.call();
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;
  @override
  int forwardKeyDisposition(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) =>
      nvInputDispositionPassThrough;
  @override
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    interceptsBack.dispose();
    _focused.dispose();
    super.dispose();
  }
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

int _addInput(
  SceneBuilder b,
  int parent,
  Rect rect, {
  String value = '',
  String placeholder = '',
  bool disabled = false,
  int maxLength = 0,
  int valueGen = 0,
  int listeners = 0,
}) {
  final n = b.node(rect, parent: parent);
  b
    ..str(_textInputShape, n, TextInputTable.value, value)
    ..str(_textInputShape, n, TextInputTable.placeholder, placeholder);
  if (maxLength > 0) b.optBits(_textInputShape, n, TextInputTable.maxLength, maxLength);
  if (listeners != 0) b.events(_textInputShape, n, TextInputTable.eventsWord, listeners);
  if (disabled) b.bits(interactionShape, n, InteractionTable.disabled, 1);
  if (valueGen != 0) b.bits(_textInputShape, n, TextInputTable.valueGen, valueGen);
  return n;
}

SceneReader _twoInputsScene({
  int frameId = 1,
  int epoch = 0,
  bool includeFirst = true,
  String firstVal = 'first',
  String secondVal = 'second',
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 300, 160));
  if (includeFirst) {
    _addInput(b, root, const Rect.fromLTWH(10, 10, 200, 40), value: firstVal);
  } else {
    // Keep node slot stability so second input keeps its exact NodeId.
    b.node(const Rect.fromLTWH(0, 0, 1, 1), parent: root);
  }
  _addInput(b, root, const Rect.fromLTWH(10, 70, 200, 40), value: secondVal);
  return b.build(frameId: Key64(frameId, 0), sceneEpoch: epoch);
}

SceneReader _scrollClippedScene({required int frameId, required double scrollY, String value = 'clipped'}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 300, 120));
  final scroller = b.node(const Rect.fromLTWH(0, 0, 300, 100), parent: root);
  b
    ..bits(scrollShape, scroller, ScrollTable.axes, NvScrollAxes.vertical)
    ..bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.hidden)
    ..f32(visualShape, scroller, VisualTable.opacity, 1.0)
    ..scrollOffset(scroller, 0, scrollY);
  _addInput(b, scroller, const Rect.fromLTWH(10, 10, 200, 40), value: value);
  return b.build(frameId: Key64(frameId, 0));
}

Widget _wrapCanvas(_FakeController c, {List<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays}) => Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 300,
        height: 160,
        child: NvCanvasView(
          controller: c,
          tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
          overlays: overlays ?? const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()],
        ),
      ),
    );

void main() {
  testWidgets('blur and blur-while-composing flush clamped change before blur and clear focus on disposal',
      (tester) async {
    final allComp =
        TextInputTable.listenerCompositionStart | TextInputTable.listenerCompositionUpdate | TextInputTable.listenerCompositionEnd;
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 300, 160));
    final inputNode = _addInput(b1, r1, const Rect.fromLTWH(10, 10, 200, 40), value: '', maxLength: 4, listeners: allComp);
    final c = _FakeController(b1.build(frameId: const Key64(1, 0)), synchronous: false);
    addTearDown(c.dispose);

    final externalFocus = FocusNode();
    addTearDown(externalFocus.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Overlay(
          initialEntries: <OverlayEntry>[
            OverlayEntry(
              builder: (_) => Column(
                children: <Widget>[
                  Focus(focusNode: externalFocus, child: const SizedBox(width: 40, height: 20)),
                  SizedBox(
                    width: 300,
                    height: 160,
                    child: NvCanvasView(
                      controller: c,
                      overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()],
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
    await tester.pump();

    await tester.tap(find.byType(EditableText));
    await tester.pump();
    expect(c.focusedNodeId, inputNode);

    // Start composing, then blur by focusing an external node: must emit compositionEnd + clamped change + blur.
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'blurredtext',
        selection: TextSelection.collapsed(offset: 11),
        composing: TextRange(start: 0, end: 11),
      ),
    );
    await tester.pump();
    externalFocus.requestFocus();
    await tester.pump();

    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'blur');
    expect(c.focusedNodeId, 0);
    final compEndIdx = c.dispatched.indexWhere((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionEnd);
    final changeIdx = c.dispatched.indexWhere((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange);
    final blurIdx = c.dispatched.indexWhere((e) => e.interaction == NvInteractionEvent.blur);
    expect(compEndIdx, greaterThanOrEqualTo(0));
    expect(changeIdx, greaterThan(compEndIdx));
    expect(blurIdx, greaterThan(changeIdx));
    expect(c.dispatched[changeIdx].text, 'blur');

    // Re-focus, then unmount the overlay while focused: dispose() must clear focusedNodeId and dispatch blur.
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    expect(c.focusedNodeId, inputNode);
    c.dispatched.clear();
    final b2 = SceneBuilder()..node(const Rect.fromLTWH(0, 0, 300, 160));
    c.publish(b2.build(frameId: const Key64(2, 0)));
    await tester.pump();
    expect(find.byType(EditableText), findsNothing);
    expect(c.focusedNodeId, 0);
    expect(c.dispatched.any((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == inputNode), isTrue);
  });

  testWidgets('disabled input sets IgnorePointer and readOnly, and ValueGeneration reset replays after composition cancel',
      (tester) async {
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 300, 160));
    _addInput(b1, r1, const Rect.fromLTWH(10, 10, 200, 40), value: 'locked', disabled: true, valueGen: 1);
    final c = _FakeController(b1.build(frameId: const Key64(1, 0)), synchronous: false);
    addTearDown(c.dispose);

    await tester.pumpWidget(_wrapCanvas(c));
    await tester.pump();

    final editable = tester.widget<EditableText>(find.byType(EditableText));
    expect(editable.readOnly, isTrue);
    final ignore = tester.widgetList<IgnorePointer>(find.ancestor(of: find.byType(EditableText), matching: find.byType(IgnorePointer))).first;
    expect(ignore.ignoring, isTrue);

    // Enable the field, enter local edit, compose, publish ValueGeneration reset, then cancel composition.
    SceneReader enabledScene(int frame, String val, int gen) {
      final b = SceneBuilder();
      final r = b.node(const Rect.fromLTWH(0, 0, 300, 160));
      _addInput(b, r, const Rect.fromLTWH(10, 10, 200, 40), value: val, valueGen: gen);
      return b.build(frameId: Key64(frame, 0));
    }

    c.publish(enabledScene(2, 'base', 1));
    await tester.pump();
    await tester.enterText(find.byType(EditableText), 'local');
    await tester.pump();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'localpre',
        selection: TextSelection.collapsed(offset: 8),
        composing: TextRange(start: 5, end: 8),
      ),
    );
    await tester.pump();

    // Reset frame arrives while composing: must not clobber active preedit.
    c.publish(enabledScene(3, 'base', 2));
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'localpre');

    // Cancel composition back to 'local': deferred ValueGeneration reset replays -> 'base'.
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'local', selection: TextSelection.collapsed(offset: 5)),
    );
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'base');

    // Synchronous verdict advances valueGen so the subsequent identical frame does not force a reset.
    c.synchronous = true;
    var nextFrame = 4;
    c.onDispatch = (events) {
      for (final ev in events) {
        if (ev.table == TextInputTable.key && ev.event == TextInputTable.eventChange) {
          c.publish(enabledScene(nextFrame++, ev.text.toUpperCase(), 3));
        }
      }
    };
    await tester.enterText(find.byType(EditableText), 'ok');
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'OK');
  });

  testWidgets('unmounting first of two sibling inputs preserves second input focus and local state', (tester) async {
    final c = _FakeController(_twoInputsScene(frameId: 1), synchronous: false);
    addTearDown(c.dispose);

    await tester.pumpWidget(_wrapCanvas(c));
    await tester.pump();

    final inputs = find.byType(EditableText);
    expect(inputs, findsNWidgets(2));
    final secondBefore = tester.widget<EditableText>(inputs.at(1));
    final secondController = secondBefore.controller;
    final secondFocus = secondBefore.focusNode;

    await tester.tap(inputs.at(1));
    await tester.pump();
    await tester.enterText(inputs.at(1), 'edited-second');
    await tester.pump();
    expect(secondFocus.hasFocus, isTrue);

    // Unmount first sibling: outer Positioned ValueKey must preserve second sibling's State, focus, and text.
    c.publish(_twoInputsScene(frameId: 2, includeFirst: false));
    await tester.pump();

    expect(find.byType(EditableText), findsOneWidget);
    final secondAfter = tester.widget<EditableText>(find.byType(EditableText));
    expect(identical(secondAfter.controller, secondController), isTrue);
    expect(identical(secondAfter.focusNode, secondFocus), isTrue);
    expect(secondAfter.focusNode.hasFocus, isTrue);
    expect(secondAfter.controller.text, 'edited-second');
  });

  testWidgets('the keyboard stays for a field that the app opens in answer to a press', (tester) async {
    const first = 2, second = 3, empty = Offset(290, 150);
    final c = _FakeController(_twoInputsScene(includeFirst: false), synchronous: false);
    addTearDown(c.dispose);
    await tester.pumpWidget(_wrapCanvas(c));
    await tester.pump();
    Future<void> press(Offset at) async {
      await tester.tapAt(at);
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
    }

    bool isEditing(int at) => tester.widget<EditableText>(find.byType(EditableText).at(at)).focusNode.hasPrimaryFocus;
    await press(const Offset(100, 90));
    expect((c.focusedNodeId, isEditing(0), tester.testTextInput.isVisible), (second, true, true));
    tester.testTextInput.log.clear();

    // A cell of a table becomes its editor, in the next frame.
    c.onPress = () {
      c.setFocusedNodeForTest(0);
      WidgetsBinding.instance.scheduleFrameCallback((_) {
        c
          ..publish(_twoInputsScene(frameId: 2))
          ..setFocusedNodeForTest(first);
      });
    };
    await press(empty);
    expect((c.focusedNodeId, isEditing(0), isEditing(1)), (first, true, false));
    expect(tester.testTextInput.isVisible, isTrue);
    expect([for (final call in tester.testTextInput.log) call.method], isNot(contains('TextInput.hide')));
    tester.testTextInput.enterText('typed');
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText).at(0)).controller.text, 'typed');

    // Nothing opens: the keyboard goes.
    c.onPress = () => c.setFocusedNodeForTest(0);
    await press(empty);
    expect((c.focusedNodeId, isEditing(0), tester.testTextInput.isVisible), (0, false, false));
    expect(tester.testTextInput.hasAnyClients, isFalse);
  });

  testWidgets('scroll clip hide->show preserves RenderNvCanvas identity and scene epoch reset remounts fresh state',
      (tester) async {
    final c = _FakeController(_scrollClippedScene(frameId: 1, scrollY: 0), synchronous: false);
    addTearDown(c.dispose);

    await tester.pumpWidget(_wrapCanvas(c));
    await tester.pump();

    final renderBefore = tester.allRenderObjects.whereType<RenderNvCanvas>().single;
    expect(find.byType(EditableText), findsOneWidget);

    // Scroll input completely out of clip rect (0 active overlays): RenderNvCanvas must NOT remount!
    c.publish(_scrollClippedScene(frameId: 2, scrollY: 200));
    await tester.pump();
    expect(find.byType(EditableText), findsNothing);
    final renderHidden = tester.allRenderObjects.whereType<RenderNvCanvas>().single;
    expect(identical(renderBefore, renderHidden), isTrue);

    // Scroll input back into view: same RenderNvCanvas instance!
    c.publish(_scrollClippedScene(frameId: 3, scrollY: 0));
    await tester.pump();
    expect(find.byType(EditableText), findsOneWidget);
    final renderShown = tester.allRenderObjects.whereType<RenderNvCanvas>().single;
    expect(identical(renderBefore, renderShown), isTrue);

    // Scene epoch reset with the same nodeId remounts fresh overlay widget state with the new value.
    await tester.enterText(find.byType(EditableText), 'stale-local');
    await tester.pump();
    final ctrlBeforeEpoch = tester.widget<EditableText>(find.byType(EditableText)).controller;
    c.publish(_twoInputsScene(frameId: 4, epoch: 1, includeFirst: false, secondVal: 'fresh-epoch'));
    await tester.pump();
    final ctrlAfterEpoch = tester.widget<EditableText>(find.byType(EditableText)).controller;
    expect(identical(ctrlBeforeEpoch, ctrlAfterEpoch), isFalse);
    expect(ctrlAfterEpoch.text, 'fresh-epoch');
  });

  testWidgets('0-input frames bypass NvCanvasView setState rebuilds completely', (tester) async {
    SceneReader noInputScene(int frameId) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 120));
      b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
      return b.build(frameId: Key64(frameId, 0));
    }

    final c = _FakeController(noInputScene(1));
    addTearDown(c.dispose);
    var overlayBuilds = 0;

    final countingOverlay = _CountingOverlay(() => overlayBuilds++);
    await tester.pumpWidget(_wrapCanvas(c, overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[countingOverlay]));
    await tester.pump();

    final canvasElement = tester.element(find.byType(NvCanvasView));
    var dirtyCount = 0;
    for (var frame = 2; frame <= 10; frame++) {
      c.publish(noInputScene(frame));
      if (canvasElement.dirty) dirtyCount++;
      await tester.pump();
    }
    expect(dirtyCount, 0, reason: '0-input frames must not call setState on NvCanvasView');
    expect(overlayBuilds, 0);
  });

  testWidgets('unmount after focus moved emits no duplicate Blur and disabled/hidden transition immediately blurs',
      (tester) async {
    SceneReader sceneWith({required int frameId, bool includeInput = true, bool disabled = false, bool hidden = false}) {
      final b = SceneBuilder();
      final r = b.node(const Rect.fromLTWH(0, 0, 300, 120));
      if (includeInput) {
        final id = _addInput(b, r, const Rect.fromLTWH(10, 10, 200, 40), value: '', disabled: disabled);
        if (hidden) b.bits(visualShape, id, VisualTable.visibility, NvVisibility.hidden);
      }
      return b.build(frameId: Key64(frameId, 0));
    }

    final c = _FakeController(sceneWith(frameId: 1), synchronous: false);
    addTearDown(c.dispose);
    await tester.pumpWidget(_wrapCanvas(c));
    await tester.pump();

    await tester.tap(find.byType(EditableText));
    await tester.pump();
    final inputNodeId = c.focusedNodeId;
    expect(inputNodeId, isNot(0));
    expect(tester.widget<EditableText>(find.byType(EditableText)).focusNode.hasFocus, isTrue);

    // Transition disabled false -> true while focused: overlay must immediately blur & report Blur.
    c.dispatched.clear();
    c.publish(sceneWith(frameId: 2, disabled: true));
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).focusNode.hasFocus, isFalse);
    expect(
      c.dispatched.where((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == inputNodeId).length,
      1,
      reason: 'disabling a focused input must emit exactly one Blur',
    );

    // Re-enable and re-focus, then move controller focus elsewhere before unmounting: zero duplicate Blur!
    c.publish(sceneWith(frameId: 3, disabled: false));
    await tester.pump();
    tester.widget<EditableText>(find.byType(EditableText)).focusNode.requestFocus();
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).focusNode.hasFocus, isTrue);

    c.setFocusedNodeForTest(999);
    c.dispatched.clear();
    c.publish(sceneWith(frameId: 4, includeInput: false));
    await tester.pump();
    expect(
      c.dispatched.where((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == inputNodeId),
      isEmpty,
      reason: 'unmounting an input after focus already moved must not emit a duplicate Blur',
    );
  });
}

final class _CountingOverlay extends NvTableOverlay<NvTextInputOverlaySnapshot> {
  _CountingOverlay(this.onBuild);
  final VoidCallback onBuild;
  final NvTextInputFlutterOverlay _inner = const NvTextInputFlutterOverlay();

  @override
  Key64 get tableKey => _inner.tableKey;

  @override
  NvTextInputOverlaySnapshot? capture(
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
      _inner.capture(tree, table, row, index, visualRect, textStyle,
          visible: visible, disabled: disabled, zOrder: zOrder, clipRect: clipRect, transform: transform, resources: resources);

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, NvTextInputOverlaySnapshot snapshot) {
    onBuild();
    return _inner.buildOverlay(context, controller, snapshot);
  }
}
