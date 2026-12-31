// Live `libnv_runtime` + kitchen-sink E2E test for `standard-flutter` (`standardFlutterOverlays()`
// = real `NvTextInputFlutterOverlay` + `standardFlutterTablePainters()`) mounted in `NvCanvasView`:
// exercises real focus movement (click, Tab, Shift+Tab), hardware key dispatch (Enter, Escape,
// shortcut suppression), and Flutter `TextInputClient` / IME editing deltas (text insertion,
// composition/preedit, selection change & replacement, Backspace, commit, submit) round-tripping
// through `NvCanvasController` -> `libnv_runtime` -> updated `NvSceneView` `TextInputTable` rows.
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink`');
  }
  return path;
}

int _byTestId(NvCanvasController c, String testId) => c.withTree((t) {
      final table = t.s.findTable(DebugIdTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        final r = t.s.rowOf(table, i);
        if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) {
          return t.s.nodeId(i);
        }
      }
      return 0;
    });

String _inputValue(NvCanvasController c, int nodeId) => c.withTree((t) {
      final idx = t.s.indexOf(nodeId);
      if (idx < 0) return '';
      final table = t.s.findTable(TextInputTable.key);
      final row = t.s.rowOf(table, idx);
      return row >= 0 ? t.s.str(table!, row, TextInputTable.value) : '';
    });

Future<void> _settle(WidgetTester tester, NvCanvasController c) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

void main() {
  testWidgets('standard-flutter TextInput overlay + IME deltas + keyboard focus round-trip through live libnv_runtime',
      (tester) async {
    final c = NvCanvasController.open(
      runtimeLibrary: _lib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(_lib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink')),
    );
    final seen = <RuntimeEvent>[];
    c.onEvent = seen.add;
    addTearDown(() {
      if (!c.isDisposed) c.dispose();
    });

    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 900,
          height: 1200,
          child: NvCanvasView(
            controller: c,
            tablePainters: standardFlutterTablePainters(),
            layerPainters: standardFlutterLayerPainters(),
            overlays: standardFlutterOverlays(),
            autofocus: true,
          ),
        ),
      ),
    ));
    await _settle(tester, c);
    expect(c.frameCount, greaterThan(0));
    expect(c.dispatchIsSynchronous, isTrue);

    final inputNode = _byTestId(c, 'ks-shortcut-input');
    expect(inputNode, isNot(0));
    expect(_inputValue(c, inputNode), '');

    // Scroll the kitchen-sink content container so `ks-shortcut-input` is inside the clip viewport.
    final (scroller, targetY) = c.withTree((t) {
      var scrollId = 0;
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (t.s.isLive(i) && t.isScrollContainer(i) && !t.isDisplayNone(i) &&
            t.contentSize(i).height > t.rectOf(i).height + 50) {
          scrollId = t.s.nodeId(i);
          break;
        }
      }
      return (scrollId, t.visualRect(t.s.indexOf(inputNode)).top);
    });
    if (scroller != 0 && targetY > 900) {
      c.session.scrollBy(scroller, 0, targetY - 200);
      c.tick();
      await _settle(tester, c);
    }

    // Locate the real `NvTextInputFlutterOverlay`'s EditableText by FocusNode debugLabel.
    final editableFinder = find.byWidgetPredicate(
      (w) => w is EditableText && w.focusNode.debugLabel == 'NvTextInput($inputNode)',
    );
    expect(editableFinder, findsOneWidget);

    // 1. Focus the TextInput node via controller focus / tap and verify EditableText syncs focus.
    seen.clear();
    await tester.tap(editableFinder);
    await _settle(tester, c);
    expect(c.focusedNodeId, inputNode);
    expect(tester.widget<EditableText>(editableFinder).focusNode.hasFocus, isTrue);
    expect(seen.any((e) => e.interaction == NvInteractionEvent.focus && e.nodeId == inputNode), isTrue);

    // 2. Real Flutter TextInputClient insertion: synchronous tick publishes the new value into libnv_runtime
    //    without NvControlledText snapping the EditableText back to "".
    final frameBeforeInsert = c.session.metrics().frameId;
    seen.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'NativeView', selection: TextSelection.collapsed(offset: 10)),
    );
    await _settle(tester, c);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeInsert));
    expect(_inputValue(c, inputNode), 'NativeView', reason: 'live libnv_runtime accepted inserted text');
    expect(tester.widget<EditableText>(editableFinder).controller.text, 'NativeView',
        reason: 'controlled sync preserves accepted text without snap-back');
    expect(
      seen.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange && e.text == 'NativeView'),
      isTrue,
    );

    // 3. Active IME composition / preedit: zero mid-composition change events; runtime keeps committed value.
    seen.clear();
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'NativeView nihon',
        selection: TextSelection.collapsed(offset: 16),
        composing: TextRange(start: 11, end: 16),
      ),
    );
    await _settle(tester, c);
    expect(
      seen.where((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventChange),
      isEmpty,
      reason: 'IME preedit must not dispatch premature change events',
    );
    expect(_inputValue(c, inputNode), 'NativeView');

    // 4. IME commit (clearing composing range): commits Unicode text through libnv_runtime.
    final frameBeforeCommit = c.session.metrics().frameId;
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'NativeView 日本', selection: TextSelection.collapsed(offset: 13)),
    );
    await _settle(tester, c);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeCommit));
    expect(_inputValue(c, inputNode), 'NativeView 日本');
    expect(tester.widget<EditableText>(editableFinder).controller.text, 'NativeView 日本');

    // 5. Selection change & replacement + Backspace deletion round-trip cleanly.
    final editable = tester.widget<EditableText>(editableFinder);
    editable.controller.selection = const TextSelection(baseOffset: 0, extentOffset: 10);
    await tester.pump();
    expect(editable.controller.selection, const TextSelection(baseOffset: 0, extentOffset: 10));

    final frameBeforeReplace = c.session.metrics().frameId;
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'NV 日本', selection: TextSelection.collapsed(offset: 2)),
    );
    await _settle(tester, c);
    expect(c.session.metrics().frameId, greaterThan(frameBeforeReplace));
    expect(_inputValue(c, inputNode), 'NV 日本');

    // Backspace deletion (removing last grapheme).
    tester.testTextInput.updateEditingValue(
      const TextEditingValue(text: 'NV 日', selection: TextSelection.collapsed(offset: 4)),
    );
    await _settle(tester, c);
    expect(_inputValue(c, inputNode), 'NV 日');

    // 6. Tab moves focus off EditableText onto the next focusable control (ks-shortcut-modal-open),
    //    reclaiming primary keyboard focus for NvCanvasView; Shift+Tab moves right back into EditableText.
    final modalOpener = _byTestId(c, 'ks-shortcut-modal-open');
    expect(modalOpener, isNot(0));
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await _settle(tester, c);
    expect(c.focusedNodeId, modalOpener, reason: 'Tab advanced from ks-shortcut-input to ks-shortcut-modal-open');
    expect(tester.widget<EditableText>(editableFinder).focusNode.hasFocus, isFalse);

    // Shift+Tab moves focus right back into ks-shortcut-input and re-focuses EditableText.
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await _settle(tester, c);
    expect(c.focusedNodeId, inputNode);
    expect(tester.widget<EditableText>(editableFinder).focusNode.hasFocus, isTrue);

    // 7. Submit action dispatches TextInputTable.eventSubmit with the live committed text.
    seen.clear();
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await _settle(tester, c);
    expect(
      seen.any((e) => e.table == TextInputTable.key && e.event == TextInputTable.eventSubmit && e.text == 'NV 日'),
      isTrue,
      reason: 'submit dispatches live committed value',
    );

    // 8. A mouse focuses the modal opener on the way down, Enter opens the modal, Escape closes it.
    final openerCenter = c.withTree((t) => t.visualRect(t.s.indexOf(modalOpener)).center);
    final down = await tester.startGesture(openerCenter, kind: PointerDeviceKind.mouse);
    await down.cancel();
    await _settle(tester, c);
    expect(c.focusedNodeId, modalOpener);

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await _settle(tester, c);
    expect(c.closeRequestTarget.value, isNot(0), reason: 'Enter opened modal via live libnv_runtime');

    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue);
    await _settle(tester, c);
    expect(c.closeRequestTarget.value, 0, reason: 'Escape close-request closed modal cleanly');
  });
}
