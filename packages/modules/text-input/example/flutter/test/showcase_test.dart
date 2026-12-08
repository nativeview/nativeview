import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';
import 'package:nativeview_text_input_showcase/main.dart';
import 'package:nativeview_text_input_showcase/src/controller.dart';
import 'package:nativeview_text_input_showcase/src/state.dart';

Future<Uint8List> _rasterizeTablePainter(TextInputShowcaseState state, int width, int height) async {
  final resources = InMemorySpansResources();
  var spansResId = 0;
  if (state.enableSpans) {
    final spans = buildShowcaseSpans(state.value);
    if (spans.isNotEmpty) {
      resources.setSpansBytes(encodeTextInputSpans(spans));
      spansResId = kShowcaseSpansResId;
    }
  }
  final scene = buildTextInputScene(
    state,
    Size(width.toDouble(), height.toDouble()),
    frameId: 1,
    spansDirty: true,
    spansResourceId: spansResId,
  );
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvTextInputTablePainter()],
  );
  ui.Picture? picture;
  ui.Image? image;
  try {
    painter.paint(canvas, NvSceneTree(scene, resources: resources), Offset.zero, resources: resources);
    picture = recorder.endRecording();
    image = await picture.toImage(width, height);
    final byteData = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    return byteData!.buffer.asUint8List();
  } finally {
    image?.dispose();
    picture?.dispose();
    painter.dispose();
  }
}

bool _hasStyledSpanColorPixel(Uint8List rgba) {
  for (var i = 0; i + 3 < rgba.length; i += 4) {
    final r = rgba[i];
    final g = rgba[i + 1];
    final b = rgba[i + 2];
    // Matches cyan (`deploy`), yellow (`nv.text_input`), or crimson (`@urgent`) span ink.
    final cyan = r < 55 && g > 95 && b > 125;
    final yellow = r > 200 && g > 170 && b < 80;
    final crimson = r > 170 && g < 90 && b < 110;
    if (cyan || yellow || crimson) return true;
  }
  return false;
}

void main() {
  testWidgets('interactive presets, EditableText Change/Submit, hints, password suppression, and clear', (
    tester,
  ) async {
    await tester.pumpWidget(const TextInputShowcaseApp());
    await tester.pumpAndSettle();

    // 1. Plain Text preset mounts live EditableText with "Ada Lovelace".
    final editableFinder = find.byType(EditableText);
    expect(editableFinder, findsOneWidget);
    var editable = tester.widget<EditableText>(editableFinder);
    expect(editable.controller.text, 'Ada Lovelace');
    expect(editable.obscureText, isFalse);

    // Real user edit fires Change and controlled echo; done action fires Submit.
    await tester.enterText(editableFinder, 'Grace Hopper');
    await tester.pump();
    expect(find.textContaining('Changes: 1'), findsOneWidget);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(find.textContaining('Submits: 1'), findsOneWidget);
    expect(find.textContaining('Last submit: "Grace Hopper"'), findsOneWidget);

    // 2. Email preset sets emailAddress keyboardType and email autofill hint.
    await tester.tap(find.widgetWithText(ChoiceChip, 'Email'));
    await tester.pumpAndSettle();
    editable = tester.widget<EditableText>(editableFinder);
    expect(editable.controller.text, 'ada@nativeview.dev');
    expect(editable.keyboardType, TextInputType.emailAddress);
    expect(editable.autofillHints, contains(AutofillHints.email));

    // 3. Password preset (secure=true, multiline=true) forces obscureText=true and single-line maxLines=1.
    await tester.tap(find.widgetWithText(ChoiceChip, 'Password'));
    await tester.pumpAndSettle();
    editable = tester.widget<EditableText>(editableFinder);
    expect(editable.obscureText, isTrue);
    expect(editable.maxLines, 1);
    expect(find.textContaining('Mode: password (single-line)'), findsOneWidget);

    // 4. Multiline preset configures multiline EditableText (`maxLines == null`).
    await tester.tap(find.widgetWithText(ChoiceChip, 'Multiline'));
    await tester.pumpAndSettle();
    editable = tester.widget<EditableText>(editableFinder);
    expect(editable.maxLines, isNull);
    expect(editable.keyboardType, TextInputType.multiline);

    // 5. Styled Spans preset activates NvTextInputSpansController with styled TextSpan children.
    await tester.tap(find.widgetWithText(ChoiceChip, 'Styled Spans'));
    await tester.pumpAndSettle();
    editable = tester.widget<EditableText>(editableFinder);
    expect(editable.controller, isA<NvRichTextEditingController>());
    final spanTree = editable.controller.buildTextSpan(
      context: tester.element(editableFinder),
      style: const TextStyle(fontSize: 15.0, color: Color(0xFF0F172A)),
      withComposing: false,
    );
    expect(spanTree.children, isNotNull);
    expect(spanTree.children!.length, greaterThanOrEqualTo(4));

    // 6. Controlled Clear increments value_gen and clears text without emitting spurious Change.
    await tester.tap(find.widgetWithText(OutlinedButton, 'Clear'));
    await tester.pumpAndSettle();
    editable = tester.widget<EditableText>(editableFinder);
    expect(editable.controller.text, isEmpty);
    expect(find.textContaining('Changes: 1'), findsOneWidget);
  });

  test('NvTextInputTablePainter paints distinct styled-span pixels and suppresses spans when secure', () async {
    final styledState = TextInputShowcaseState()..applyPreset(FieldPreset.styledSpans);
    final styledRgba = await _rasterizeTablePainter(styledState, 460, 48);
    expect(_hasStyledSpanColorPixel(styledRgba), isTrue);

    final passwordState = TextInputShowcaseState()
      ..applyPreset(FieldPreset.password)
      ..enableSpans = true;
    final passwordRgba = await _rasterizeTablePainter(passwordState, 460, 48);
    expect(_hasStyledSpanColorPixel(passwordRgba), isFalse);
  });

  test('ShowcaseCanvasController implements NvCanvasController contract cleanly', () {
    final state = TextInputShowcaseState()..applyPreset(FieldPreset.styledSpans);
    final controller = ShowcaseCanvasController(state);
    addTearDown(controller.dispose);

    // withTree must expose the controller's NvSceneResources instance.
    expect(controller.withTree((tree) => identical(tree.resources, controller.resources)), isTrue);

    // Tab focus traversal: enters the input node, then yields at boundary when NO_WRAP is set.
    expect(controller.focusedNodeId, 0);
    expect(controller.traverseFocus(reverse: false), isTrue);
    expect(controller.focusedNodeId, kShowcaseInputNodeId);
    expect(controller.traverseFocus(reverse: false), isFalse);
    expect(controller.focusedNodeId, 0);

    // Wrapping traversal stays on the showcase input node.
    expect(controller.traverseFocus(reverse: true, flags: 0), isTrue);
    expect(controller.focusedNodeId, kShowcaseInputNodeId);
    expect(controller.traverseFocus(reverse: true, flags: 0), isTrue);
    expect(controller.focusedNodeId, kShowcaseInputNodeId);

    // Scheduling, pointer/wheel routing, and overlay leaf-measurer sync must never throw.
    expect(() => controller.scheduleTick(), returnsNormally);
    expect(
      controller.dispatchPointer(RuntimeEvent.pointerRaw(NvInteractionEvent.pointerDown, 10, 10, pointerId: 1)),
      0,
    );
    expect(controller.dispatchWheel(kShowcaseInputNodeId, const Offset(0, 24)), isFalse);
    const overlays = <NvTableOverlay<NvOverlayNodeSnapshot>>[NvTextInputFlutterOverlay()];
    expect(controller.syncOverlayLeafMeasurers(overlays), isFalse);
    final NvCanvasController asBase = controller;
    expect(asBase.syncOverlayLeafMeasurers(overlays), isFalse);
  });

  testWidgets('live Tab traversal on mounted showcase never throws NoSuchMethodError', (tester) async {
    await tester.pumpWidget(const TextInputShowcaseApp());
    await tester.pumpAndSettle();

    await tester.tap(find.byType(EditableText));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pump();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();

    expect(tester.takeException(), isNull);
  });
}
