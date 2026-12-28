import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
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

final class _SelectionFakeController extends ChangeNotifier implements NvCanvasController {
  _SelectionFakeController(this._scene, {this.synchronous = false});

  SceneReader _scene;
  bool synchronous;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  void Function(List<RuntimeEvent>)? onDispatch;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void publish(SceneReader next) {
    _scene = next;
    _closeTarget.value = next.facts.closeTarget;
    notifyListeners();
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
    _focused.value = focused ? nodeId : 0;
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
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;
  @override
  int forwardKeyDisposition(String key, String code,
      {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) {
    dispatched.add(RuntimeEvent.key(
      down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp,
      (nodeId ?? focusedNodeId) != 0 ? (nodeId ?? focusedNodeId) : rootNodeId,
      key, code, modifiers: modifiers, composing: composing, keyCode: keyCode,
    ));
    return nvInputDispositionPassThrough;
  }
  @override
  bool forwardKey(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      false;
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

SceneReader _selectionScene({
  int frameId = 1,
  String value = '',
  int valueGen = 0,
  int selectionStart = 0,
  int selectionEnd = 0,
  int selectionGen = 0,
  int maxLength = 0,
  bool readOnly = false,
  int listeners = TextInputTable.listenerChange | TextInputTable.listenerSelectionChange,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 320, 120));
  b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
  final input = b.node(const Rect.fromLTWH(10, 20, 260, 40), parent: root);
  b
    ..str(_textInputShape, input, TextInputTable.value, value)
    ..bits(_textInputShape, input, TextInputTable.readOnly, readOnly ? 1 : 0)
    ..bits(_textInputShape, input, TextInputTable.valueGen, valueGen)
    ..bits(_textInputShape, input, TextInputTable.selectionStart, selectionStart)
    ..bits(_textInputShape, input, TextInputTable.selectionEnd, selectionEnd)
    ..bits(_textInputShape, input, TextInputTable.selectionGen, selectionGen);
  if (maxLength > 0) {
    b.optBits(_textInputShape, input, TextInputTable.maxLength, maxLength);
  }
  if (listeners != 0) {
    b.events(_textInputShape, input, TextInputTable.eventsWord, listeners);
  }
  return b.build(frameId: Key64(frameId, 0));
}

Widget _mount(_SelectionFakeController c) => Directionality(
      textDirection: TextDirection.ltr,
      child: Overlay(
        initialEntries: <OverlayEntry>[
          OverlayEntry(
            builder: (_) => Align(
              alignment: Alignment.topLeft,
              child: SizedBox(
                width: 320,
                height: 120,
                child: NvCanvasView(
                  controller: c,
                  tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
                  overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()],
                ),
              ),
            ),
          ),
        ],
      ),
    );

void main() {
  testWidgets('emits directional UTF-8 SelectionChange across emoji/CJK and respects listener mask + echo dedup',
      (tester) async {
    // "a🚀你b": 'a'=0..1(u16 0..1), '🚀'=1..5(u16 1..3), '你'=5..8(u16 3..4), 'b'=8..9(u16 4..5)
    const sample = 'a\u{1F680}\u4F60b';
    final c = _SelectionFakeController(_selectionScene(value: sample));
    addTearDown(c.dispose);

    await tester.pumpWidget(_mount(c));
    await tester.pump();

    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;

    // Forward selection across emoji + CJK: u16 (1, 4) -> UTF-8 (1, 8).
    c.dispatched.clear();
    ctrl().selection = const TextSelection(baseOffset: 1, extentOffset: 4);
    await tester.pump();
    var selEvents = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange)
        .toList();
    expect(selEvents, hasLength(1));
    expect(selEvents.single.rawPayload, <int>[1, 8, 1, 0, 0, 0]);
    expect(decodeTextInputSelectionPayload(selEvents.single.rawPayload), const NvTextSelection(1, 8));

    // Backward selection preserving baseOffset > extentOffset: u16 (4, 1) -> UTF-8 (8, 1).
    c.dispatched.clear();
    ctrl().selection = const TextSelection(baseOffset: 4, extentOffset: 1);
    await tester.pump();
    selEvents = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange)
        .toList();
    expect(selEvents, hasLength(1));
    expect(selEvents.single.rawPayload, <int>[8, 1, 1, 0, 0, 0]);

    // Duplicate selection notification does not emit echo.
    c.dispatched.clear();
    ctrl().value = const TextEditingValue(text: sample, selection: TextSelection(baseOffset: 4, extentOffset: 1));
    await tester.pump();
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );

    // Mid-surrogate UTF-16 offset (u16 2 inside 🚀) clamps down safely to UTF-8 byte 1.
    c.dispatched.clear();
    ctrl().selection = const TextSelection.collapsed(offset: 2);
    await tester.pump();
    selEvents = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange)
        .toList();
    expect(selEvents, hasLength(1));
    expect(selEvents.single.rawPayload, <int>[1, 1, 1, 0, 0, 0]);

    // Unsubscribed node emits zero SelectionChange events.
    c.publish(_selectionScene(frameId: 2, value: sample, listeners: TextInputTable.listenerChange));
    await tester.pump();
    c.dispatched.clear();
    ctrl().selection = const TextSelection.collapsed(offset: 5);
    await tester.pump();
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );
  });

  testWidgets('applies controlled selectionGen on mount, after valueGen sync, clamps boundaries, and suppresses echo',
      (tester) async {
    const sample = 'a\u{1F680}\u4F60b';
    // Initial mount with non-zero selectionGen applies clamped backward selection without echo.
    // UTF-8 (7, 2) -> clamps down to (5, 1) -> UTF-16 (3, 1).
    final c = _SelectionFakeController(
      _selectionScene(frameId: 1, value: sample, selectionStart: 7, selectionEnd: 2, selectionGen: 1),
    );
    addTearDown(c.dispose);

    await tester.pumpWidget(_mount(c));
    await tester.pump();

    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;
    expect(ctrl().selection, const TextSelection(baseOffset: 3, extentOffset: 1));
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );

    // Same selectionGen does not overwrite a subsequent user selection.
    ctrl().selection = const TextSelection.collapsed(offset: 5);
    await tester.pump();
    c.publish(_selectionScene(frameId: 2, value: sample, selectionStart: 0, selectionEnd: 0, selectionGen: 1));
    await tester.pump();
    expect(ctrl().selection, const TextSelection.collapsed(offset: 5));

    // selectionGen == 0 is host-owned and never overwrites user selection.
    c.publish(_selectionScene(frameId: 3, value: sample, selectionStart: 0, selectionEnd: 1, selectionGen: 0));
    await tester.pump();
    expect(ctrl().selection, const TextSelection.collapsed(offset: 5));

    // Simultaneous value + valueGen + selectionGen update applies selection atomically AFTER value sync,
    // without echoing SelectionChange.
    c.dispatched.clear();
    const updated = '\u{1F680}hello'; // 🚀=0..4 (u16 0..2), hello=4..9 (u16 2..7)
    c.publish(
      _selectionScene(
        frameId: 4,
        value: updated,
        valueGen: 2,
        selectionStart: 9,
        selectionEnd: 4,
        selectionGen: 2,
      ),
    );
    await tester.pump();
    expect(ctrl().text, updated);
    expect(ctrl().selection, const TextSelection(baseOffset: 7, extentOffset: 2));
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );

    // Re-reporting identical selection from IME/controller is suppressed as echo.
    ctrl().value = const TextEditingValue(text: updated, selection: TextSelection(baseOffset: 7, extentOffset: 2));
    await tester.pump();
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );
  });

  testWidgets('attaches atomic UTF-8 selection payload on Change and applies synchronous transform + selectionGen',
      (tester) async {
    final c = _SelectionFakeController(
      _selectionScene(frameId: 1, value: '', valueGen: 1, selectionGen: 0),
      synchronous: true,
    );
    addTearDown(c.dispose);

    await tester.pumpWidget(_mount(c));
    await tester.pump();

    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;

    // 1. User types emoji + ASCII; Change carries post-edit UTF-8 caret atomically without duplicate SelectionChange.
    var frame = 2;
    c.onDispatch = (events) {
      for (final ev in events) {
        if (ev.table == TextInputTable.key && ev.event == TextInputTable.eventChange) {
          c.publish(_selectionScene(frameId: frame++, value: ev.text, valueGen: 1, selectionGen: 0));
        }
      }
    };
    c.dispatched.clear();
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    c.dispatched.clear();

    const typed = 'hi\u{1F680}'; // UTF-8 len = 6, UTF-16 len = 4
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: typed, selection: TextSelection.collapsed(offset: 4)),
    );
    await tester.pump();
    final changes = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange)
        .toList();
    expect(changes, hasLength(1));
    expect(changes.single.text, typed);
    expect(changes.single.rawPayload, <int>[6, 6, 1, 0, 0, 0]);
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );

    // 2. Synchronous auto-pair transform: typing "(" expands to "()" and bumps selectionGen to place caret at 1.
    c.onDispatch = (events) {
      for (final ev in events) {
        if (ev.table == TextInputTable.key && ev.event == TextInputTable.eventChange && ev.text == '(') {
          c.publish(
            _selectionScene(
              frameId: frame++,
              value: '()',
              valueGen: 2,
              selectionStart: 1,
              selectionEnd: 1,
              selectionGen: 3,
            ),
          );
        }
      }
    };
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: '(', selection: TextSelection.collapsed(offset: 1)),
    );
    await tester.pump();
    expect(ctrl().text, '()');
    expect(ctrl().selection, const TextSelection.collapsed(offset: 1));
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );
  });

  testWidgets('suppresses SelectionChange during IME composition and replays deferred selectionGen on cancel',
      (tester) async {
    final allListeners = TextInputTable.listenerChange |
        TextInputTable.listenerSelectionChange |
        TextInputTable.listenerCompositionStart |
        TextInputTable.listenerCompositionUpdate |
        TextInputTable.listenerCompositionEnd;
    final c = _SelectionFakeController(
      _selectionScene(frameId: 1, value: 'base', valueGen: 1, selectionGen: 1, selectionStart: 4, selectionEnd: 4, listeners: allListeners),
      synchronous: false,
    );
    addTearDown(c.dispose);

    await tester.pumpWidget(_mount(c));
    await tester.pump();

    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    c.dispatched.clear();

    // Active IME composition updates selection & preedit: must NOT emit SelectionChange or Change.
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'basepre',
        selection: TextSelection.collapsed(offset: 7),
        composing: TextRange(start: 4, end: 7),
      ),
    );
    await tester.pump();
    expect(
      c.dispatched.where((e) =>
          e.table == TextInputTable.key &&
          (e.event == TextInputTable.eventChange || e.event == TextInputTable.eventSelectionChange)),
      isEmpty,
    );

    // Controlled selectionGen arrives while composing: deferred so active IME composition stays intact.
    c.publish(
      _selectionScene(
        frameId: 2,
        value: 'base',
        valueGen: 1,
        selectionStart: 0,
        selectionEnd: 4,
        selectionGen: 2,
        listeners: allListeners,
      ),
    );
    await tester.pump();
    expect(ctrl().text, 'basepre');
    expect(ctrl().value.composing, const TextRange(start: 4, end: 7));

    // Cancel composition back to 'base': deferred selectionGen=2 replays (0, 4) without echo!
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'base', selection: TextSelection.collapsed(offset: 4)),
    );
    await tester.pump();
    expect(ctrl().text, 'base');
    expect(ctrl().selection, const TextSelection(baseOffset: 0, extentOffset: 4));
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionEnd),
      hasLength(1),
    );
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
      isEmpty,
    );
  });

  testWidgets('readOnly field still emits SelectionChange and maxLength-clamped Change carries clamped caret',
      (tester) async {
    final c = _SelectionFakeController(
      _selectionScene(frameId: 1, value: 'readonly', readOnly: true),
      synchronous: false,
    );
    addTearDown(c.dispose);

    await tester.pumpWidget(_mount(c));
    await tester.pump();

    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;
    c.dispatched.clear();
    ctrl().selection = const TextSelection(baseOffset: 0, extentOffset: 4);
    await tester.pump();
    final selEvents = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange)
        .toList();
    expect(selEvents, hasLength(1));
    expect(selEvents.single.rawPayload, <int>[0, 4, 1, 0, 0, 0]);

    // Editable field with maxLength=2 clamps "a🚀b" -> "a🚀" (UTF-8 len 5) and reports caret (5, 5).
    c.publish(_selectionScene(frameId: 2, value: '', valueGen: 2, maxLength: 2, readOnly: false));
    await tester.pump();
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'a\u{1F680}b', selection: TextSelection.collapsed(offset: 4)),
    );
    await tester.pump();
    final changes = c.dispatched
        .where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange)
        .toList();
    expect(changes, hasLength(1));
    expect(changes.single.text, 'a\u{1F680}');
    expect(changes.single.rawPayload, <int>[5, 5, 1, 0, 0, 0]);
  });

  for (final synchronous in <bool>[false, true]) {
    testWidgets('IME commit consumes deferred selectionGen so the next frame does not yank the caret '
        '(synchronous: $synchronous)', (tester) async {
      final c = _SelectionFakeController(_selectionScene(frameId: 1, value: 'hello'), synchronous: synchronous);
      addTearDown(c.dispose);
      await tester.pumpWidget(_mount(c));
      await tester.pump();
      TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;
      await tester.tap(find.byType(EditableText));
      await tester.pump();

      tester.testTextInput.updateEditingValue(
        const TextEditingValue(
          text: 'helloworld',
          selection: TextSelection.collapsed(offset: 10),
          composing: TextRange(start: 5, end: 10),
        ),
      );
      await tester.pump();
      // App requests caret (1, 1) with selectionGen = 1 while composing -> deferred.
      c.publish(_selectionScene(frameId: 2, value: 'hello', selectionStart: 1, selectionEnd: 1, selectionGen: 1));
      await tester.pump();
      expect(ctrl().text, 'helloworld');

      // Accepting app: the verdict frame echoes the committed text and still carries selectionGen = 1.
      var frame = 3;
      c.onDispatch = (events) {
        for (final ev in events) {
          if (ev.table == TextInputTable.key && ev.event == TextInputTable.eventChange) {
            c.publish(_selectionScene(frameId: frame++, value: ev.text, selectionStart: 1, selectionEnd: 1, selectionGen: 1));
          }
        }
      };
      c.dispatched.clear();
      tester.testTextInput.updateEditingValue(
        const TextEditingValue(text: 'helloworld', selection: TextSelection.collapsed(offset: 10)),
      );
      await tester.pump();
      await tester.pump();
      expect(ctrl().text, 'helloworld');
      expect(c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange),
          hasLength(1));
      expect(ctrl().selection, const TextSelection.collapsed(offset: 10), reason: 'commit keeps the user caret');

      // The next frame repeating selectionGen = 1 must not yank the caret back to (1, 1).
      c.onDispatch = null;
      c.publish(_selectionScene(frameId: frame++, value: 'helloworld', selectionStart: 1, selectionEnd: 1, selectionGen: 1));
      await tester.pump();
      expect(ctrl().selection, const TextSelection.collapsed(offset: 10), reason: 'stale selectionGen ignored');

      // A fresh generation still applies, without echo.
      c.publish(_selectionScene(frameId: frame++, value: 'helloworld', selectionStart: 2, selectionEnd: 7, selectionGen: 2));
      await tester.pump();
      expect(ctrl().selection, const TextSelection(baseOffset: 2, extentOffset: 7));
      expect(
        c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionChange),
        isEmpty,
      );
    });
  }

  testWidgets('selectionGen 0 during IME hands selection back to the host before the commit', (tester) async {
    final c = _SelectionFakeController(
      _selectionScene(frameId: 1, value: 'hello', selectionStart: 5, selectionEnd: 5, selectionGen: 1),
    );
    addTearDown(c.dispose);
    await tester.pumpWidget(_mount(c));
    await tester.pump();
    TextEditingController ctrl() => tester.widget<EditableText>(find.byType(EditableText)).controller;
    await tester.tap(find.byType(EditableText));
    await tester.pump();

    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'helloworld',
        selection: TextSelection.collapsed(offset: 10),
        composing: TextRange(start: 5, end: 10),
      ),
    );
    await tester.pump();
    c.publish(_selectionScene(frameId: 2, value: 'hello'));
    await tester.pump();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'helloworld', selection: TextSelection.collapsed(offset: 10)),
    );
    await tester.pump();
    expect(ctrl().selection, const TextSelection.collapsed(offset: 10));

    // The app re-arms generation 1 right after the commit: it applies because gen 0 reset the baseline.
    c.publish(_selectionScene(frameId: 3, value: 'helloworld', selectionStart: 3, selectionEnd: 3, selectionGen: 1));
    await tester.pump();
    expect(ctrl().selection, const TextSelection.collapsed(offset: 3));
  });

  testWidgets('uncontrolled typing emits live SelectionRect when listenerSelectionRect is set', (tester) async {
    final c = _SelectionFakeController(
      _selectionScene(
        frameId: 1, value: 'hi',
        listeners: TextInputTable.listenerChange | TextInputTable.listenerSelectionRect,
      ),
    );
    addTearDown(c.dispose);
    await tester.pumpWidget(_mount(c));
    await tester.pump();
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'hi!', selection: TextSelection.collapsed(offset: 3)),
    );
    await tester.pump();
    await tester.pump();
    final rects = c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSelectionRect);
    expect(rects, isNotEmpty, reason: 'typing in uncontrolled input must refresh live SelectionRect');
  });

  testWidgets('paste shortcut in focused text overlay forwards KeyDown at most once', (tester) async {
    final c = _SelectionFakeController(_selectionScene(frameId: 1, value: 'hi'));
    addTearDown(c.dispose);
    await tester.pumpWidget(_mount(c));
    await tester.pump();
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    c.dispatched.clear();
    final mod = defaultTargetPlatform == TargetPlatform.macOS
        ? LogicalKeyboardKey.metaLeft
        : LogicalKeyboardKey.controlLeft;
    await tester.sendKeyDownEvent(mod);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.keyV);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.keyV);
    await tester.sendKeyUpEvent(mod);
    await tester.pump();
    final vDowns = c.dispatched.where((e) =>
        e.table == 0 && e.event == NvInteractionEvent.keyDown && e.key.toLowerCase() == 'v');
    expect(vDowns.length, lessThanOrEqualTo(1), reason: 'paste shortcut must never double-dispatch KeyDown');
  });
}
