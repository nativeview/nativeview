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

/// Pure-Dart fake [NvCanvasController] that feeds [SceneBuilder] frames directly to real
/// [NvCanvasView] + [NvTextInputFlutterOverlay] widgets without loading a native dylib.
final class _FakeCanvasController extends ChangeNotifier implements NvCanvasController {
  _FakeCanvasController(this._scene, {this.synchronous = true});

  SceneReader _scene;
  bool synchronous;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  void Function(List<RuntimeEvent>)? onDispatch;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;
  bool absorbingFrame = false;
  int tickCalls = 0;
  bool Function()? onTick;

  void setFocused(int nodeId) => _focused.value = nodeId;

  void publish(SceneReader next) {
    _scene = next;
    _closeTarget.value = next.facts.closeTarget;
    notifyListeners();
  }

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => absorbingFrame;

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
  bool tick([double dtSeconds = 0]) {
    tickCalls++;
    if (onTick != null) return onTick!();
    return false;
  }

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
    dispatch(<RuntimeEvent>[
      RuntimeEvent.key(
        down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp,
        (nodeId ?? focusedNodeId) != 0 ? (nodeId ?? focusedNodeId) : rootNodeId,
        key,
        code,
        modifiers: modifiers,
        composing: composing,
        keyCode: keyCode,
      ),
    ]);
    return nvInputDispositionConsumed;
  }

  @override
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      forwardKeyDisposition(key, code, down: down, modifiers: modifiers, composing: composing, keyCode: keyCode) !=
      nvInputDispositionPassThrough;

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

SceneReader _inputScene({
  int frameId = 1,
  int epoch = 0,
  String value = '',
  String placeholder = '',
  bool secure = false,
  bool multiline = false,
  bool readOnly = false,
  bool disabled = false,
  int inputKind = NvInputKind.text,
  int inputMode = NvInputMode.text,
  int? autofill,
  int maxLength = 0,
  int valueGen = 0,
  int listeners = 0,
  bool includeInput = true,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 300, 120));
  b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
  if (includeInput) {
    final input = b.node(const Rect.fromLTWH(10, 20, 200, 40), parent: root);
    b
      ..str(_textInputShape, input, TextInputTable.value, value)
      ..str(_textInputShape, input, TextInputTable.placeholder, placeholder)
      ..bits(_textInputShape, input, TextInputTable.secure, secure ? 1 : 0)
      ..bits(_textInputShape, input, TextInputTable.multiline, multiline ? 1 : 0)
      ..bits(_textInputShape, input, TextInputTable.readOnly, readOnly ? 1 : 0)
      ..bits(_textInputShape, input, TextInputTable.inputKind, inputKind)
      ..bits(_textInputShape, input, TextInputTable.inputMode, inputMode);
    if (autofill != null) {
      b.optBits(_textInputShape, input, TextInputTable.autofill, autofill);
    }
    if (maxLength > 0) {
      b.optBits(_textInputShape, input, TextInputTable.maxLength, maxLength);
    }
    if (listeners != 0) {
      b.events(_textInputShape, input, TextInputTable.eventsWord, listeners);
    }
    if (disabled) {
      b.bits(interactionShape, input, InteractionTable.disabled, 1);
    }
    if (valueGen != 0) {
      b.bits(_textInputShape, input, TextInputTable.valueGen, valueGen);
    }
  }
  return b.build(frameId: Key64(frameId, 0), sceneEpoch: epoch);
}

void main() {
  test('hints cover all 16 autofill variants, input modes, secure passwords, and grapheme clamping', () {
    expect(NvTextInputFlutterHints.autofillHints(null), isNull);
    expect(NvTextInputFlutterHints.autofillHints(NvAutofillHint.off), isNull);
    final expectedHints = <int, String>{
      NvAutofillHint.name: AutofillHints.name,
      NvAutofillHint.givenName: AutofillHints.givenName,
      NvAutofillHint.familyName: AutofillHints.familyName,
      NvAutofillHint.email: AutofillHints.email,
      NvAutofillHint.username: AutofillHints.username,
      NvAutofillHint.currentPassword: AutofillHints.password,
      NvAutofillHint.newPassword: AutofillHints.newPassword,
      NvAutofillHint.oneTimeCode: AutofillHints.oneTimeCode,
      NvAutofillHint.tel: AutofillHints.telephoneNumber,
      NvAutofillHint.streetAddress: AutofillHints.streetAddressLine1,
      NvAutofillHint.postalCode: AutofillHints.postalCode,
      NvAutofillHint.country: AutofillHints.countryName,
      NvAutofillHint.ccNumber: AutofillHints.creditCardNumber,
      NvAutofillHint.ccExp: AutofillHints.creditCardExpirationDate,
      NvAutofillHint.ccCsc: AutofillHints.creditCardSecurityCode,
    };
    for (final entry in expectedHints.entries) {
      expect(NvTextInputFlutterHints.autofillHints(entry.key), <String>[entry.value]);
    }

    expect(
      NvTextInputFlutterHints.keyboardType(
        secure: false,
        multiline: false,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.email,
      ),
      TextInputType.emailAddress,
    );
    expect(
      NvTextInputFlutterHints.keyboardType(
        secure: true,
        multiline: false,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.numeric,
      ),
      const TextInputType.numberWithOptions(decimal: false),
    );
    expect(
      NvTextInputFlutterHints.keyboardType(
        secure: true,
        multiline: true,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.text,
      ),
      TextInputType.visiblePassword,
    );
    expect(
      NvTextInputFlutterHints.inputAction(
        secure: false,
        multiline: false,
        inputKind: NvInputKind.search,
        inputMode: NvInputMode.text,
      ),
      TextInputAction.search,
    );
    expect(
      NvTextInputFlutterHints.inputAction(
        secure: false,
        multiline: true,
        inputKind: NvInputKind.search,
        inputMode: NvInputMode.search,
      ),
      TextInputAction.newline,
    );
    expect(
      NvTextInputFlutterHints.inputAction(
        secure: true,
        multiline: true,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.text,
      ),
      TextInputAction.done,
    );
    expect(
      NvTextInputFlutterHints.capitalization(
        secure: false,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.text,
        autofill: NvAutofillHint.name,
      ),
      TextCapitalization.words,
    );
    expect(
      NvTextInputFlutterHints.autocorrect(
        secure: false,
        inputKind: NvInputKind.text,
        inputMode: NvInputMode.text,
        autofill: NvAutofillHint.oneTimeCode,
      ),
      isFalse,
    );

    const zwj = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}';
    expect(NvTextInputFlutterHints.clampGraphemes('12345678', 6), '123456');
    expect(NvTextInputFlutterHints.clampGraphemes('$zwj$zwj${zwj}12', 4), '$zwj$zwj${zwj}1');
    expect(NvTextInputFlutterHints.wellFormedUtf16('abc\uD83D'), 'abc\uFFFD');
  });

  testWidgets('NvTextInputTablePainter paints placeholder and exposes secure text-field semantics', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
    final input = b.node(const Rect.fromLTWH(0, 50, 100, 40), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color, TypographyTable.fontSize])
      ..bits(typographyShape, root, TypographyTable.color, packRgba(255, 0, 0))
      ..f32(typographyShape, root, TypographyTable.fontSize, 10)
      ..str(_textInputShape, input, TextInputTable.placeholder, 'Search');
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvTextInputTablePainter()]);
    final px = (await tester.runAsync(
      () => rasterize(100, 100, (c) => painter.paint(c, b.tree(), Offset.zero)),
    ))!;
    painter.dispose();
    expect(pixelAt(px, 100, 3, 58), (255, 255, 255, 255));
    final (r, g, bl, _) = pixelAt(px, 100, 3, 68);
    expect((r, g, bl) != (255, 255, 255) && bl > r, isTrue, reason: 'placeholder painted ($r,$g,$bl)');

    final sb = SceneBuilder();
    final r2 = sb.node(const Rect.fromLTWH(0, 0, 200, 100));
    final pwd = sb.node(const Rect.fromLTWH(0, 0, 100, 40), parent: r2);
    sb
      ..str(_textInputShape, pwd, TextInputTable.value, 'héllo')
      ..bits(_textInputShape, pwd, TextInputTable.secure, 1)
      ..str(_textInputShape, pwd, TextInputTable.placeholder, 'Password');
    final asm = NvCanvasSemanticsAssembler();
    final nodes = asm.build(
      sb.tree(),
      const Rect.fromLTWH(0, 0, 200, 100),
      (_, __) {},
      tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
    );
    expect(nodes, hasLength(1));
    final sem = nodes.single.getSemanticsData();
    expect(sem.label, 'Password');
    expect(sem.value, '•••••');
    expect(sem.flagsCollection.isTextField, isTrue);
  });

  testWidgets('NvTextInputFlutterOverlay supports controlled sync, transform, reject, and ValueGeneration reset',
      (tester) async {
    final c = _FakeCanvasController(_inputScene(value: 'fixed', valueGen: 1), synchronous: true);
    addTearDown(c.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 120,
          child: NvCanvasView(
            controller: c,
            tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    EditableText editable() => tester.widget<EditableText>(find.byType(EditableText));
    expect(editable().controller.text, 'fixed');

    // 1. Synchronous reject: app leaves value as "fixed", widget snaps back.
    await tester.enterText(find.byType(EditableText), 'fixed!');
    await tester.pump();
    expect(editable().controller.text, 'fixed');
    expect(
      c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange).last.text,
      'fixed!',
    );

    // 2. Synchronous transform: app uppercases inside dispatch.
    var frame = 2;
    c.onDispatch = (events) {
      for (final ev in events) {
        if (ev.table == TextInputTable.key && ev.event == TextInputTable.eventChange) {
          c.publish(_inputScene(frameId: frame++, value: ev.text.toUpperCase(), valueGen: 1));
        }
      }
    };
    await tester.enterText(find.byType(EditableText), 'hello');
    await tester.pump();
    expect(editable().controller.text, 'HELLO');

    // 3. Paired echo suppression + ValueGeneration forced reset.
    c.onDispatch = null;
    c.synchronous = false;
    await tester.enterText(find.byType(EditableText), 'ab');
    await tester.pump();
    await tester.enterText(find.byType(EditableText), 'abc');
    await tester.pump();
    expect(editable().controller.text, 'abc');

    // Late echo of "ab" must not clobber newer "abc".
    c.publish(_inputScene(frameId: frame++, value: 'ab', valueGen: 1));
    await tester.pump();
    expect(editable().controller.text, 'abc');

    // Bumping ValueGeneration resets the widget even to the same string!
    c.publish(_inputScene(frameId: frame++, value: 'HELLO', valueGen: 2));
    await tester.pump();
    expect(editable().controller.text, 'HELLO');
  });

  testWidgets('NvTextInputFlutterOverlay handles IME composition, maxLength, submit, hints, focus/blur, and unmount',
      (tester) async {
    final allComp =
        TextInputTable.listenerCompositionStart | TextInputTable.listenerCompositionUpdate | TextInputTable.listenerCompositionEnd;
    final c = _FakeCanvasController(
      _inputScene(
        value: '',
        placeholder: 'Search...',
        secure: false,
        inputKind: NvInputKind.search,
        autofill: NvAutofillHint.email,
        maxLength: 4,
        listeners: allComp,
      ),
      synchronous: false,
    );
    addTearDown(c.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 120,
          child: NvCanvasView(
            controller: c,
            tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Search...'), findsOneWidget);
    final widgetBefore = tester.widget<EditableText>(find.byType(EditableText));
    expect(widgetBefore.textInputAction, TextInputAction.search);
    expect(widgetBefore.autofillHints, const <String>[AutofillHints.email]);

    // Focus the field via tap.
    await tester.tap(find.byType(EditableText));
    await tester.pump();
    expect(c.dispatched.any((e) => e.interaction == NvInteractionEvent.focus), isTrue);

    // Active IME composition: 0 mid-composition change events; emits compositionStart + compositionUpdate.
    c.dispatched.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'hello',
        selection: TextSelection.collapsed(offset: 5),
        composing: TextRange(start: 0, end: 5),
      ),
    );
    await tester.pump();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'helloworld',
        selection: TextSelection.collapsed(offset: 10),
        composing: TextRange(start: 0, end: 10),
      ),
    );
    await tester.pump();
    expect(c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange), isEmpty);
    expect(c.dispatched.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionStart && e.text == 'hello'), isTrue);
    expect(c.dispatched.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionUpdate && e.text == 'helloworld'), isTrue);

    // Submitting while composing flushes compositionEnd, clamps to maxLength=4 ("hell"), emits change + submit.
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pump();
    expect(tester.widget<EditableText>(find.byType(EditableText)).controller.text, 'hell');
    expect(c.dispatched.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventCompositionEnd), isTrue);
    expect(c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange).last.text, 'hell');
    expect(c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSubmit).last.text, 'hell');

    // Secure + readOnly + multiline clamps maxLines to 1, uses visiblePassword & done, and single-line placeholder.
    c.publish(_inputScene(frameId: 2, value: '', valueGen: 1, placeholder: 'Pass...', secure: true, multiline: true, readOnly: true));
    await tester.pump();
    final secured = tester.widget<EditableText>(find.byType(EditableText));
    expect(secured.obscureText, isTrue);
    expect(secured.readOnly, isTrue);
    expect(secured.maxLines, 1);
    expect(secured.keyboardType, TextInputType.visiblePassword);
    expect(secured.textInputAction, TextInputAction.done);
    expect(tester.widget<Text>(find.text('Pass...')).maxLines, 1);

    // Non-secure multiline switches to unbounded maxLines.
    c.publish(_inputScene(frameId: 3, value: 'line1\nline2', secure: false, multiline: true));
    await tester.pump();
    final multi = tester.widget<EditableText>(find.byType(EditableText));
    expect(multi.obscureText, isFalse);
    expect(multi.maxLines, isNull);

    // Detach / unmount removes EditableText cleanly without errors.
    c.publish(_inputScene(frameId: 4, includeInput: false));
    await tester.pump();
    expect(find.byType(EditableText), findsNothing);
  });

  testWidgets('controller focusedNode syncs EditableText focus and selection editing emits exact text', (tester) async {
    final c = _FakeCanvasController(_inputScene(value: 'hello world'), synchronous: false);
    addTearDown(c.dispose);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 400,
          height: 200,
          child: NvCanvasView(controller: c, overlays: const [NvTextInputFlutterOverlay()], autofocus: true),
        ),
      ),
    );
    await tester.pump();

    final editable = tester.widget<EditableText>(find.byType(EditableText));
    expect(editable.focusNode.hasFocus, isFalse);

    // Programmatic / Tab focus transition to the TextInput node focuses EditableText without duplicate Focus events.
    c.dispatched.clear();
    c.setFocused(2);
    await tester.pump();
    expect(editable.focusNode.hasFocus, isTrue);
    expect(c.dispatched.where((e) => e.interaction == NvInteractionEvent.focus), isEmpty);

    // Selection & replacement through IME updates controller and emits TextInput change without canvas stealing keys.
    editable.controller.selection = const TextSelection(baseOffset: 0, extentOffset: 5);
    await tester.pump();
    expect(editable.controller.selection, const TextSelection(baseOffset: 0, extentOffset: 5));
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'hi world', selection: TextSelection.collapsed(offset: 2)),
    );
    await tester.pump();
    expect(editable.controller.text, 'hi world');
    expect(c.dispatched.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange).last.text,
        'hi world');

    // Moving controller focus back to a canvas node blurs EditableText and reclaims canvas primary focus.
    c.dispatched.clear();
    c.setFocused(99);
    await tester.pump();
    expect(editable.focusNode.hasFocus, isFalse);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyK);
    expect(c.dispatched.any((e) => e.interaction == NvInteractionEvent.keyDown && e.nodeId == 99 && e.code == 'KeyK'),
        isTrue, reason: 'canvas reclaimed primary keyboard focus after focus left TextInput overlay');
  });

  testWidgets('disabling a composing input mid-build and focusing off while absorbing defer tick safely', (tester) async {
    final c = _FakeCanvasController(_inputScene(value: ''), synchronous: true);
    var tickDuringAbsorb = false;
    c.onTick = () {
      if (c.absorbingFrame) tickDuringAbsorb = true;
      // Mirror real `NvCanvasController.tick() -> _absorbFrame -> notifyListeners() -> setState()`:
      // if called synchronously during `didUpdateWidget` (build phase), Flutter throws!
      c.notifyListeners();
      return true;
    };
    addTearDown(c.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 400,
          height: 200,
          child: NvCanvasView(controller: c, overlays: const [NvTextInputFlutterOverlay()], autofocus: true),
        ),
      ),
    );
    await tester.pump();
    c.setFocused(2);
    await tester.pump();

    // Enter active IME composition on the focused input.
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'nihao',
        selection: TextSelection.collapsed(offset: 5),
        composing: TextRange(start: 0, end: 5),
      ),
    );
    await tester.pump();

    // Case 1: Programmatic focus move off a composing input while `_absorbFrame` is active must
    // NOT call `tick()` re-entrantly during absorb, and flushes cleanly once absorb finishes.
    c.tickCalls = 0;
    c.absorbingFrame = true;
    c.setFocused(0);
    expect(tickDuringAbsorb, isFalse, reason: 'tick() must not re-enter _absorbFrame');
    expect(c.tickCalls, 0);
    c.absorbingFrame = false;
    await tester.pump();
    expect(c.tickCalls, greaterThanOrEqualTo(1));
    expect(tester.takeException(), isNull);

    // Re-focus and re-enter composition.
    c.setFocused(2);
    await tester.pump();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'kanji',
        selection: TextSelection.collapsed(offset: 5),
        composing: TextRange(start: 0, end: 5),
      ),
    );
    await tester.pump();

    // Case 2: Disabling the composing input triggers `didUpdateWidget -> _onControllerFocusChanged ->
    // _reconcileEditingValue(forceEndComposition: true)` during build; deferred tick must NOT throw
    // `setState() called during build`.
    c.tickCalls = 0;
    c.publish(_inputScene(frameId: 2, value: '', disabled: true));
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(c.tickCalls, greaterThanOrEqualTo(1));
  });
}
