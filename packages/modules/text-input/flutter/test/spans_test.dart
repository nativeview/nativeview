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

final class _SpansFakeController extends ChangeNotifier implements NvCanvasController {
  _SpansFakeController(this._scene, this._resources);

  SceneReader _scene;
  NvSceneResources _resources;
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void publish(SceneReader next, {NvSceneResources? resources}) {
    _scene = next;
    if (resources != null) _resources = resources;
    notifyListeners();
  }

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => true;
  @override
  bool get dispatchIsSynchronous => false;
  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => _resources;
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene, resources: _resources));
  @override
  void dispatch(List<RuntimeEvent> events) {}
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
  bool forwardKey(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      false;

  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    _focused.dispose();
    super.dispose();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

SceneReader _spansScene({
  required int frameId,
  required String value,
  int spansId = 0,
  bool secure = false,
  int inputKind = NvInputKind.text,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 300, 120));
  final input = b.node(const Rect.fromLTWH(10, 20, 240, 40), parent: root);
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
    ..str(_textInputShape, input, TextInputTable.value, value)
    ..bits(_textInputShape, input, TextInputTable.secure, secure ? 1 : 0)
    ..bits(_textInputShape, input, TextInputTable.inputKind, inputKind);
  if (spansId != 0) {
    b.bits(_textInputShape, input, TextInputTable.spans, spansId);
  }
  return b.build(frameId: Key64(frameId, 0));
}

void main() {
  testWidgets('NvRichTextEditingController builds styled TextSpans across ASCII and emoji surrogate pairs',
      (tester) async {
    final blue = packTextInputSpanRgba(37, 99, 235, 255);
    final bg = packTextInputSpanRgba(226, 232, 240, 255);
    // "🚀你好a": 🚀 = UTF-8 0..4 (u16 0..2), 你 = 4..7 (u16 2..3), 好 = 7..10 (u16 3..4), a = 10..11 (u16 4..5)
    const sample = '\u{1F680}\u4F60\u597Da';
    final spans = decodeTextInputSpans(
      encodeTextInputSpans(<NvTextInputSpan>[
        NvTextInputSpan(
          startByte: 0,
          endByte: 4,
          colorRgba: blue,
          fontWeight: 700,
          flags: nvTextInputSpanFlagItalic,
        ),
        NvTextInputSpan(
          startByte: 4,
          endByte: 7,
          backgroundRgba: bg,
          fontWeight: 500,
          flags: nvTextInputSpanFlagMonospace | nvTextInputSpanFlagUnderline | nvTextInputSpanFlagStrikethrough,
        ),
        NvTextInputSpan(
          startByte: 10,
          endByte: 11,
          flags: nvTextInputSpanFlagStrikethrough,
        ),
      ]),
    )!;

    final controller = NvRichTextEditingController(text: sample, spans: spans);
    addTearDown(controller.dispose);

    late BuildContext capturedContext;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Builder(
          builder: (ctx) {
            capturedContext = ctx;
            return const SizedBox.shrink();
          },
        ),
      ),
    );

    const baseStyle = TextStyle(fontSize: 16, color: Color(0xFF111111));
    final built = controller.buildTextSpan(context: capturedContext, style: baseStyle, withComposing: false);
    final children = built.children!.cast<TextSpan>();
    expect(children.map((c) => c.text).toList(), <String>['\u{1F680}', '\u4F60', '\u597D', 'a']);

    expect(children[0].style?.color, const Color.fromARGB(255, 37, 99, 235));
    expect(children[0].style?.fontWeight, FontWeight.w700);
    expect(children[0].style?.fontStyle, FontStyle.italic);

    expect(children[1].style?.backgroundColor, const Color.fromARGB(255, 226, 232, 240));
    expect(children[1].style?.fontWeight, FontWeight.w500);
    expect(children[1].style?.fontFamily, 'monospace');
    expect(
      children[1].style?.decoration,
      TextDecoration.combine(const <TextDecoration>[TextDecoration.underline, TextDecoration.lineThrough]),
    );

    // Unstyled gap ("好") inherits base style cleanly.
    expect(children[2].style, isNull);
    expect(children[3].style?.decoration, TextDecoration.lineThrough);

    // Password suppression delegates cleanly to plain TextSpan without styled children.
    controller.updateSpans(spans, secure: true);
    final masked = controller.buildTextSpan(context: capturedContext, style: baseStyle, withComposing: false);
    expect(masked.text, sample);
    expect(masked.children, isNull);
  });

  testWidgets('NvRichTextEditingController preserves IME composing underline across styled runs', (tester) async {
    final red = packTextInputSpanRgba(220, 38, 38, 255);
    final spans = decodeTextInputSpans(
      encodeTextInputSpans(<NvTextInputSpan>[
        NvTextInputSpan(
          startByte: 0,
          endByte: 8,
          colorRgba: red,
          fontWeight: 700,
          flags: nvTextInputSpanFlagStrikethrough,
        ),
      ]),
    )!;
    final controller = NvRichTextEditingController(text: 'Hello world', spans: spans);
    addTearDown(controller.dispose);
    controller.value = const TextEditingValue(
      text: 'Hello world',
      selection: TextSelection(baseOffset: 2, extentOffset: 5),
      composing: TextRange(start: 6, end: 11),
    );

    late BuildContext capturedContext;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Builder(
          builder: (ctx) {
            capturedContext = ctx;
            return const SizedBox.shrink();
          },
        ),
      ),
    );

    const baseStyle = TextStyle(fontSize: 15);
    final withComp = controller.buildTextSpan(context: capturedContext, style: baseStyle, withComposing: true);
    final segs = withComp.children!.cast<TextSpan>();
    // Span covers [0, 8), composing covers [6, 11) -> splits cleanly into [0, 6), [6, 8), [8, 11).
    expect(segs.map((s) => s.text).toList(), <String>['Hello ', 'wo', 'rld']);
    expect(segs[0].style?.color, const Color.fromARGB(255, 220, 38, 38));
    expect(segs[0].style?.decoration, TextDecoration.lineThrough);

    // Overlap [6, 8) merges strikethrough + IME composing underline!
    expect(segs[1].style?.color, const Color.fromARGB(255, 220, 38, 38));
    expect(segs[1].style?.fontWeight, FontWeight.w700);
    expect(
      segs[1].style?.decoration,
      TextDecoration.combine(const <TextDecoration>[TextDecoration.underline, TextDecoration.lineThrough]),
    );

    // Tail [8, 11) carries IME composing underline alone.
    expect(segs[2].style?.decoration, TextDecoration.underline);

    // Selection remains untouched across span updates and removal.
    var notifyCount = 0;
    controller.addListener(() => notifyCount++);
    controller.updateSpans(null, secure: false);
    expect(notifyCount, 1);
    expect(controller.selection, const TextSelection(baseOffset: 2, extentOffset: 5));
    expect(controller.value.composing, const TextRange(start: 6, end: 11));
  });

  testWidgets('NvTextInputFlutterOverlay wires spans updates, selection preservation, and password suppression',
      (tester) async {
    final blue = packTextInputSpanRgba(37, 99, 235, 255);
    final green = packTextInputSpanRgba(22, 163, 74, 255);
    final res1 = InMemorySceneResources(<int, (Key64, Uint8List)>{
      10: (
        TextInputTable.spansResourceKind,
        encodeTextInputSpans(<NvTextInputSpan>[
          NvTextInputSpan(startByte: 0, endByte: 5, colorRgba: blue, fontWeight: 700),
        ]),
      ),
      11: (
        TextInputTable.spansResourceKind,
        encodeTextInputSpans(<NvTextInputSpan>[
          NvTextInputSpan(startByte: 6, endByte: 11, colorRgba: green, flags: nvTextInputSpanFlagItalic),
        ]),
      ),
    });

    final c = _SpansFakeController(_spansScene(frameId: 1, value: 'Hello world', spansId: 10), res1);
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

    NvRichTextEditingController ctrl() =>
        tester.widget<EditableText>(find.byType(EditableText)).controller as NvRichTextEditingController;

    expect(ctrl().spans, isNotNull);
    expect(ctrl().spans!.length, 1);
    expect(ctrl().secure, isFalse);

    // Set user selection, then update spans on next frame: selection preserved and zero build exceptions!
    ctrl().selection = const TextSelection(baseOffset: 1, extentOffset: 4);
    c.publish(_spansScene(frameId: 2, value: 'Hello world', spansId: 11));
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(ctrl().selection, const TextSelection(baseOffset: 1, extentOffset: 4));
    expect(ctrl().spans!.spans.single.startByte, 6);
    expect(ctrl().spans!.spans.single.italic, isTrue);

    // Toggle secure=true: spans strictly suppressed.
    c.publish(_spansScene(frameId: 3, value: 'Hello world', spansId: 11, secure: true));
    await tester.pump();
    expect(ctrl().spans, isNull);
    expect(ctrl().secure, isTrue);

    // InputKind.password (with secure=false): spans also strictly suppressed.
    c.publish(_spansScene(frameId: 4, value: 'Hello world', spansId: 11, secure: false, inputKind: NvInputKind.password));
    await tester.pump();
    expect(ctrl().spans, isNull);
    expect(ctrl().secure, isTrue);

    // Plaintext with spansId=0 clears spans cleanly.
    c.publish(_spansScene(frameId: 5, value: 'Hello world', spansId: 0, secure: false));
    await tester.pump();
    expect(ctrl().spans, isNull);
    expect(ctrl().secure, isFalse);
  });
}
