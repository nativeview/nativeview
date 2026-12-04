import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_text_input_flutter/nve_text_input_flutter.dart';

final _textInputShape = TableShape(
  TextInputTable.key,
  TextInputTable.words,
  !TextInputTable.dense,
  TextInputTable.defaults,
);

/// Pure-Dart fake [NveCanvasController] that feeds [SceneBuilder] frames directly to real
/// [NveCanvasView] + [NveTextInputFlutterOverlay] widgets without loading a native dylib.
final class _FakeCanvasController extends ChangeNotifier implements NveCanvasController {
  _FakeCanvasController(this._scene, {this.synchronous = true});

  SceneReader _scene;
  bool synchronous;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  void Function(List<RuntimeEvent>)? onDispatch;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  int _focused = 0;
  bool _disposed = false;

  void publish(SceneReader next) {
    _scene = next;
    _closeTarget.value = next.facts.closeTarget;
    notifyListeners();
  }

  @override
  bool get isDisposed => _disposed;

  @override
  bool get isPairConnected => !synchronous;

  @override
  bool get dispatchIsSynchronous => synchronous;

  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;

  @override
  int get focusedNodeId => _focused;

  @override
  String? get defaultFontFamily => null;

  @override
  NveSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});

  @override
  T withTree<T>(T Function(NveSceneTree tree) read) => read(NveSceneTree(_scene));

  @override
  void dispatch(List<RuntimeEvent> events) {
    dispatched.addAll(events);
    onDispatch?.call(events);
  }

  @override
  void reportFocus(int nodeId, {required bool focused}) {
    if (focused) {
      _focused = nodeId;
    } else if (_focused == nodeId) {
      _focused = 0;
    }
    dispatch(<RuntimeEvent>[RuntimeEvent.focus(nodeId, focused: focused)]);
  }

  @override
  void setViewport(Size size, double devicePixelRatio) {}

  @override
  int? pressHit(Offset point) => 0;

  @override
  TopLayerPress topLayerPress(Offset point, int hit, [void Function(int nodeId)? dismiss]) =>
      (outcome: OverlayPress.none, target: 0, modalBarrier: false);

  @override
  void dispatchClose(List<int> nodeIds) {}

  @override
  void focusOnPress(int hit) {}

  @override
  int? hitTest(Offset point) => null;

  @override
  int? scrollableAt(Offset point) => null;

  @override
  Offset? scrollBy(int nodeId, Offset delta) => null;

  @override
  bool isBlockedByModalBackdrop(Offset point) => false;

  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;

  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;

  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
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
  int inputKind = NveInputKind.text,
  int inputMode = NveInputMode.text,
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
    expect(NveTextInputFlutterHints.autofillHints(null), isNull);
    expect(NveTextInputFlutterHints.autofillHints(NveAutofillHint.off), isNull);
    final expectedHints = <int, String>{
      NveAutofillHint.name: AutofillHints.name,
      NveAutofillHint.givenName: AutofillHints.givenName,
      NveAutofillHint.familyName: AutofillHints.familyName,
      NveAutofillHint.email: AutofillHints.email,
      NveAutofillHint.username: AutofillHints.username,
      NveAutofillHint.currentPassword: AutofillHints.password,
      NveAutofillHint.newPassword: AutofillHints.newPassword,
      NveAutofillHint.oneTimeCode: AutofillHints.oneTimeCode,
      NveAutofillHint.tel: AutofillHints.telephoneNumber,
      NveAutofillHint.streetAddress: AutofillHints.streetAddressLine1,
      NveAutofillHint.postalCode: AutofillHints.postalCode,
      NveAutofillHint.country: AutofillHints.countryName,
      NveAutofillHint.ccNumber: AutofillHints.creditCardNumber,
      NveAutofillHint.ccExp: AutofillHints.creditCardExpirationDate,
      NveAutofillHint.ccCsc: AutofillHints.creditCardSecurityCode,
    };
    for (final entry in expectedHints.entries) {
      expect(NveTextInputFlutterHints.autofillHints(entry.key), <String>[entry.value]);
    }

    expect(
      NveTextInputFlutterHints.keyboardType(
        secure: false,
        multiline: false,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.email,
      ),
      TextInputType.emailAddress,
    );
    expect(
      NveTextInputFlutterHints.keyboardType(
        secure: true,
        multiline: false,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.numeric,
      ),
      const TextInputType.numberWithOptions(decimal: false),
    );
    expect(
      NveTextInputFlutterHints.keyboardType(
        secure: true,
        multiline: true,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.text,
      ),
      TextInputType.visiblePassword,
    );
    expect(
      NveTextInputFlutterHints.inputAction(
        secure: false,
        multiline: false,
        inputKind: NveInputKind.search,
        inputMode: NveInputMode.text,
      ),
      TextInputAction.search,
    );
    expect(
      NveTextInputFlutterHints.inputAction(
        secure: false,
        multiline: true,
        inputKind: NveInputKind.search,
        inputMode: NveInputMode.search,
      ),
      TextInputAction.newline,
    );
    expect(
      NveTextInputFlutterHints.inputAction(
        secure: true,
        multiline: true,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.text,
      ),
      TextInputAction.done,
    );
    expect(
      NveTextInputFlutterHints.capitalization(
        secure: false,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.text,
        autofill: NveAutofillHint.name,
      ),
      TextCapitalization.words,
    );
    expect(
      NveTextInputFlutterHints.autocorrect(
        secure: false,
        inputKind: NveInputKind.text,
        inputMode: NveInputMode.text,
        autofill: NveAutofillHint.oneTimeCode,
      ),
      isFalse,
    );

    const zwj = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}';
    expect(NveTextInputFlutterHints.clampGraphemes('12345678', 6), '123456');
    expect(NveTextInputFlutterHints.clampGraphemes('$zwj$zwj${zwj}12', 4), '$zwj$zwj${zwj}1');
    expect(NveTextInputFlutterHints.wellFormedUtf16('abc\uD83D'), 'abc\uFFFD');
  });

  testWidgets('NveTextInputTablePainter paints placeholder and exposes secure text-field semantics', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
    final input = b.node(const Rect.fromLTWH(0, 50, 100, 40), parent: root);
    b
      ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
      ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color, TypographyTable.fontSize])
      ..bits(typographyShape, root, TypographyTable.color, packRgba(255, 0, 0))
      ..f32(typographyShape, root, TypographyTable.fontSize, 10)
      ..str(_textInputShape, input, TextInputTable.placeholder, 'Search');
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveTextInputTablePainter()]);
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
    final asm = NveCanvasSemanticsAssembler();
    final nodes = asm.build(
      sb.tree(),
      const Rect.fromLTWH(0, 0, 200, 100),
      (_, __) {},
      tablePainters: <NveTablePainter>[NveTextInputTablePainter()],
    );
    expect(nodes, hasLength(1));
    final sem = nodes.single.getSemanticsData();
    expect(sem.label, 'Password');
    expect(sem.value, '•••••');
    expect(sem.flagsCollection.isTextField, isTrue);
  });

  testWidgets('NveTextInputFlutterOverlay supports controlled sync, transform, reject, and ValueGeneration reset',
      (tester) async {
    final c = _FakeCanvasController(_inputScene(value: 'fixed', valueGen: 1), synchronous: true);
    addTearDown(c.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 120,
          child: NveCanvasView(
            controller: c,
            tablePainters: <NveTablePainter>[NveTextInputTablePainter()],
            overlays: const <NveTableOverlay<NveOverlayNodeSnapshot>>[NveTextInputFlutterOverlay()],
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

  testWidgets('NveTextInputFlutterOverlay handles IME composition, maxLength, submit, hints, focus/blur, and unmount',
      (tester) async {
    final allComp =
        TextInputTable.listenerCompositionStart | TextInputTable.listenerCompositionUpdate | TextInputTable.listenerCompositionEnd;
    final c = _FakeCanvasController(
      _inputScene(
        value: '',
        placeholder: 'Search...',
        secure: false,
        inputKind: NveInputKind.search,
        autofill: NveAutofillHint.email,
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
          child: NveCanvasView(
            controller: c,
            tablePainters: <NveTablePainter>[NveTextInputTablePainter()],
            overlays: const <NveTableOverlay<NveOverlayNodeSnapshot>>[NveTextInputFlutterOverlay()],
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
    expect(c.dispatched.any((e) => e.interaction == NveInteractionEvent.focus), isTrue);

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
}
