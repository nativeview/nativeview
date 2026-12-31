// A press outside of a field ends what people edit, as in a browser ([INV:press-focus-conformance]): the forms of the kitchen
// sink on the live runtime, with the real text fields of the standard pack and the pointers of Flutter.
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

String _lib(String env, String stem) {
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  return Platform.environment[env] ?? '${Directory.current.path}/../../../target/debug/$name';
}

final class _Form {
  _Form(this.tester);

  /// All of the longest page.
  static const Size size = Size(900, 6000);
  static const int stays = -1;

  final WidgetTester tester;
  final NvCanvasController c = NvCanvasController.open(
    runtimeLibrary: _lib('NV_RUNTIME_LIB', 'nv_runtime'),
    app: ffi.DynamicLibrary.open(_lib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink')),
  );
  final List<RuntimeEvent> _seen = [];
  late final int email = node('ks-input-email');
  late final int password = node('ks-input-password');
  late final int button = node('ks-form-fill-valid');

  /// Around everything is an element that takes the focus itself, for the shortcuts.
  late final int page = _around(email);

  int _around(int node) => c.withTree((t) => t.s.pressFocusTarget(t.s.parentId(t.s.indexOf(node)), stays));

  Future<void> open(String section, TextDirection direction) async {
    c.onEvent = _seen.add;
    tester.view
      ..physicalSize = size
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(Directionality(
      textDirection: direction,
      child: NvCanvasView(
        controller: c,
        tablePainters: standardFlutterTablePainters(),
        layerPainters: standardFlutterLayerPainters(),
        overlays: standardFlutterOverlays(),
      ),
    ));
    await settle();
    expect(c.setProps({'section': section}), isTrue);
    await settle(frames: 30);
  }

  Future<void> close() async {
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  }

  Future<void> settle({int frames = 6}) async {
    for (var i = 0; i < frames; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(c.lastError, isNull);
  }

  int node(String testId) => c.withTree((t) {
        final table = t.s.findTable(DebugIdTable.key);
        for (var i = 1; i < t.s.nodeCapacity; i++) {
          final row = t.s.rowOf(table, i);
          if (row >= 0 && t.s.str(table!, row, DebugIdTable.testId) == testId) return t.s.nodeId(i);
        }
        throw StateError('$testId is not on the page');
      });

  Offset centerOf(int node) => c.withTree((t) => t.visualRect(t.s.indexOf(node)).center);

  int targetAt(Offset p) => c.withTree((t) => t.s.pressFocusTarget(c.session.hitTestPainted(p.dx, p.dy), stays));

  /// A place where a press moves the focus to [target].
  Offset placeOf(int target) {
    for (var y = 4.0; y < size.height; y += 9) {
      for (var x = 4.0; x < size.width; x += 13) {
        if (targetAt(Offset(x, y)) == target) return Offset(x, y);
      }
    }
    throw StateError('no place on the page is like that');
  }

  EditableText field(int node) => tester.widget<EditableText>(
      find.byWidgetPredicate((w) => w is EditableText && w.focusNode.debugLabel == 'NvTextInput($node)'));

  bool isEditing(int node) => field(node).focusNode.hasPrimaryFocus && tester.testTextInput.isVisible && c.focusedNodeId == node;

  /// People write [text] into a field, the one for the email by default.
  Future<void> edit([String text = 'draft', int? field]) async {
    final node = field ?? email;
    await tester.tapAt(centerOf(node));
    await settle();
    expect(isEditing(node), isTrue, reason: 'a tap on the field opens the keyboard');
    tester.testTextInput
      ..enterText(text)
      ..log.clear();
    await settle();
    _seen.clear();
  }

  /// What the app heard of the focus since [edit].
  List<(NvInteractionEvent, int)> get heard => [
        for (final e in _seen)
          if (e.interaction case final kind? when kind == NvInteractionEvent.focus || kind == NvInteractionEvent.blur) (kind, e.nodeId),
      ];

  bool get keyboardWentDown => tester.testTextInput.log.any((call) => call.method == 'TextInput.hide');
}

void _test(String name, Future<void> Function(_Form) body,
    {String section = 'forms', TextDirection direction = TextDirection.ltr}) {
  testWidgets(name, (tester) async {
    final form = _Form(tester);
    try {
      await form.open(section, direction);
      await body(form);
    } finally {
      await form.close();
    }
  });
}

const _blur = NvInteractionEvent.blur, _focus = NvInteractionEvent.focus;

void main() {
  for (final direction in TextDirection.values) {
    _test('a tap on an empty place ends the edit (${direction.name})', direction: direction, (form) async {
      await form.edit();
      await form.tester.tapAt(form.placeOf(form.page));
      await form.settle();
      expect(form.heard, [(_blur, form.email), (_focus, form.page)]);
      expect(form.field(form.email).focusNode.hasFocus, isFalse);
      expect(form.tester.testTextInput.isVisible, isFalse, reason: 'the keyboard goes');
      expect(form.field(form.email).controller.text, 'draft');
      await form.edit('again');
      expect(form.isEditing(form.email), isTrue, reason: 'the field can be edited again');
    });
  }

  _test('from field to field the keyboard stays', (form) async {
    await form.edit();
    await form.tester.tapAt(form.centerOf(form.password));
    await form.settle();
    expect(form.heard, [(_blur, form.email), (_focus, form.password)]);
    expect(form.isEditing(form.password), isTrue);
    expect(form.keyboardWentDown, isFalse);
  });

  _test('a button takes the focus, and its press comes once', (form) async {
    await form.edit();
    await form.tester.tapAt(form.centerOf(form.button));
    await form.settle();
    expect(form.heard, [(_blur, form.email), (_focus, form.button)]);
    expect(form.tester.testTextInput.isVisible, isFalse);
    expect(form.field(form.email).controller.text, 'architect@nv.rs', reason: 'the button did what it does');
  });

  _test('sending a message keeps the focus and the keyboard', section: 'layout', (form) async {
    final composer = form.node('ks-chat-composer');
    await form.edit('Hello', composer);
    await form.tester.tapAt(form.centerOf(form.node('ks-chat-send')));
    await form.settle();
    expect(form.node('ks-chat-sent'), isNonZero, reason: 'the button did what it does');
    expect(form.field(composer).controller.text, isEmpty);
    expect(form.heard, isEmpty);
    expect(form.isEditing(composer) && !form.keyboardWentDown, isTrue);
  });

  _test('a finger that scrolls, rests or has company is no press', (form) async {
    final p = form.placeOf(form.page);
    Future<void> stays(String what) async {
      await form.settle();
      expect(form.heard, isEmpty, reason: what);
      expect(form.isEditing(form.email), isTrue, reason: what);
    }

    await form.edit();
    final still = await form.tester.startGesture(p);
    await stays('a finger that went down');
    await still.up(timeStamp: const Duration(milliseconds: NvPressPolicy.longPressMs * 2));
    await stays('a finger that rested');

    final drag = await form.tester.startGesture(p);
    await drag.moveBy(const Offset(0, -60));
    await drag.moveBy(const Offset(0, 60));
    await drag.up();
    await stays('a drag that came back');

    final first = await form.tester.startGesture(p);
    final second = await form.tester.startGesture(p + const Offset(80, 0));
    await first.up();
    await second.up();
    await stays('two fingers');

    final gone = await form.tester.startGesture(p);
    await gone.cancel();
    await stays('a finger that the system took');

    await form.tester.tapAt(p);
    await form.settle();
    expect(form.heard, [(_blur, form.email), (_focus, form.page)], reason: 'a tap still ends the edit');
  });

  _test('a mouse moves the focus on the way down, with its primary button', (form) async {
    await form.edit();
    final p = form.placeOf(form.page);
    final other = await form.tester.startGesture(p, kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await other.up();
    await form.settle();
    expect(form.isEditing(form.email), isTrue, reason: 'the secondary button');
    final press = await form.tester.startGesture(p, kind: PointerDeviceKind.mouse);
    await form.settle();
    expect(form.heard, [(_blur, form.email), (_focus, form.page)]);
    expect(form.tester.testTextInput.isVisible, isFalse);
    await press.up();
    await form.settle();
    expect(form.heard, hasLength(2), reason: 'the release changes nothing');
  });
}
