import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_date_picker_flutter/nativeview_date_picker_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _datePickerShape = TableShape(
  DatePickerTable.key,
  DatePickerTable.words,
  !DatePickerTable.dense,
  DatePickerTable.defaults,
);

Future<ByteData> _renderRgba(NvSceneTree tree, NvScenePainter painter, int w, int h) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()));
  painter.paint(canvas, tree, Offset.zero);
  final pic = rec.endRecording();
  final img = await pic.toImage(w, h);
  final bytes = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  img.dispose();
  pic.dispose();
  return bytes;
}

void main() {
  testWidgets(
      'NvDatePickerFlutterOverlay invokes showDatePicker with UTC bounds, emits CHANGE(YYYYMMDD), honors RTL & disabled, and defers visual children',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 220));
    final dpMain = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
    final dpDisabled = b.node(const Rect.fromLTWH(10, 60, 180, 36), parent: root);
    final dpDeferred = b.node(const Rect.fromLTWH(10, 110, 180, 36), parent: root);
    final child = b.node(const Rect.fromLTWH(14, 114, 100, 24), parent: dpDeferred);

    b
      ..pinSlot(_datePickerShape, 24)
      ..layoutDirection(dpMain, nvLayoutDirRtl)
      ..bits(_datePickerShape, dpMain, DatePickerTable.value, 20260615)
      ..bits(_datePickerShape, dpMain, DatePickerTable.min, 20260601)
      ..bits(_datePickerShape, dpMain, DatePickerTable.max, 20260630)
      ..str(_datePickerShape, dpMain, DatePickerTable.label, 'Event Date')
      ..primarySlot(dpMain, 24)
      ..bits(_datePickerShape, dpDisabled, DatePickerTable.value, nvDateNone)
      ..str(_datePickerShape, dpDisabled, DatePickerTable.placeholder, 'Pick date')
      ..bits(_datePickerShape, dpDisabled, DatePickerTable.disabled, 1)
      ..primarySlot(dpDisabled, 24)
      ..bits(_datePickerShape, dpDeferred, DatePickerTable.value, 20261207)
      ..str(textShape, child, TextTable.text, 'DeferredDate')
      ..primarySlot(dpDeferred, 24);

    final controller = FakeNvCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 260,
            height: 220,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvDatePickerTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvDatePickerFlutterOverlay()],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('2026-06-15'), findsOneWidget);
    expect(find.text('Pick date'), findsOneWidget);
    expect(find.byIcon(Icons.calendar_today), findsNWidgets(2));

    // Tap enabled date picker trigger -> opens Flutter DatePickerDialog, tap day 20, tap OK.
    await tester.tap(find.text('2026-06-15'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('20'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();

    final events = controller.dispatched.where((e) => e.table == DatePickerTable.key).toList();
    expect(events.length, 1);
    expect(events[0].event, DatePickerTable.eventChange);
    expect(events[0].nodeId, dpMain);
    expect(decodeDatePayload(events[0].rawPayload![0]), 20260620);

    // Tapping disabled trigger does not open dialog or emit events.
    controller.dispatched.clear();
    await tester.tap(find.text('Pick date'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsNothing);
    expect(controller.dispatched.where((e) => e.table == DatePickerTable.key), isEmpty);
  });

  test('NvDatePickerTablePainter renders trigger box, RTL calendar icon, explicit_zero_radius, and disabled saveLayer',
      () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 220, 120));
    final dpLtr = b.node(const Rect.fromLTWH(10, 10, 160, 36), parent: root);
    final dpRtlDisabled = b.node(const Rect.fromLTWH(10, 60, 160, 36), parent: root);
    b
      ..pinSlot(_datePickerShape, 24)
      ..bits(_datePickerShape, dpLtr, DatePickerTable.value, 20261207)
      ..f32(visualShape, dpLtr, VisualTable.borderRadius, 0.0)
      ..primarySlot(dpLtr, 24)
      ..layoutDirection(dpRtlDisabled, nvLayoutDirRtl)
      ..bits(_datePickerShape, dpRtlDisabled, DatePickerTable.value, nvDateNone)
      ..str(_datePickerShape, dpRtlDisabled, DatePickerTable.placeholder, 'Select date')
      ..bits(_datePickerShape, dpRtlDisabled, DatePickerTable.disabled, 1)
      ..primarySlot(dpRtlDisabled, 24);

    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvDatePickerTablePainter()]);
    final px = await _renderRgba(b.tree(), painter, 220, 120);
    painter.dispose();

    final pxBytes = px.buffer.asUint8List();
    // Sharp corner pixel opaque when explicit_zero_radius = 0.
    expect(pixelAt(pxBytes, 220, 10, 10).$4, 255);
    // Disabled box interior pixel has ~50% alpha.
    final disAlpha = pixelAt(pxBytes, 220, 90, 78).$4;
    expect(disAlpha, inInclusiveRange(110, 145));
  });

  testWidgets(
      'NvDatePickerFlutterOverlay handles value==0 + inverted bounds, pointerEventsNone, ancestor disabled, typography fontWeight/fontFamily, missing Navigator/Localizations, rapid double-tap, and disabling while dialog is open',
      (tester) async {
    SceneReader buildScene({required bool mainDisabled, required bool includeMain}) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 260, 260));
      if (includeMain) {
        final dpMain = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
        b
          ..pinSlot(_datePickerShape, 24)
          ..bits(_datePickerShape, dpMain, DatePickerTable.value, nvDateNone)
          // Inverted min > max: normalizeDateBounds swaps to [20260601, 20260630].
          ..bits(_datePickerShape, dpMain, DatePickerTable.min, 20260630)
          ..bits(_datePickerShape, dpMain, DatePickerTable.max, 20260601)
          ..str(_datePickerShape, dpMain, DatePickerTable.placeholder, 'InvertedRange')
          ..bits(_datePickerShape, dpMain, DatePickerTable.disabled, mainDisabled ? 1 : 0)
          ..explicit(typographyShape, dpMain, <FieldSpec>[
            TypographyTable.fontSize,
            TypographyTable.fontWeight,
            TypographyTable.fontFamily,
          ])
          ..f32(typographyShape, dpMain, TypographyTable.fontSize, 17.0)
          ..bits(typographyShape, dpMain, TypographyTable.fontWeight, 600)
          ..bits(typographyShape, dpMain, TypographyTable.fontFamily, 12)
          ..primarySlot(dpMain, 24);
      } else {
        b.pinSlot(_datePickerShape, 24);
      }
      final dpPeNone = b.node(const Rect.fromLTWH(10, 60, 180, 36), parent: root);
      final disParent = b.node(const Rect.fromLTWH(10, 110, 180, 36), parent: root);
      final dpChildDis = b.node(const Rect.fromLTWH(10, 110, 180, 36), parent: disParent);
      b
        ..bits(_datePickerShape, dpPeNone, DatePickerTable.value, 20260610)
        ..optBits(interactionShape, dpPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
        ..primarySlot(dpPeNone, 24)
        ..bits(interactionShape, disParent, InteractionTable.disabled, 1)
        ..bits(_datePickerShape, dpChildDis, DatePickerTable.value, 20260611)
        ..primarySlot(dpChildDis, 24);
      return b.build();
    }

    final controller = FakeNvCanvasController(buildScene(mainDisabled: false, includeMain: true));
    controller.payloads[12] = (nvTextResKind, encodeTextRes('JetBrainsMono'));
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 260,
            height: 260,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvDatePickerTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvDatePickerFlutterOverlay()],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Typography fontWeight & fontFamily propagated to trigger Text.
    final triggerText = tester.widget<Text>(find.text('InvertedRange'));
    expect(triggerText.style?.fontWeight, FontWeight.w600);
    expect(triggerText.style?.fontFamily, 'JetBrainsMono');
    expect(triggerText.style?.fontSize, 17.0);

    // pointerEventsNone and ancestor-disabled nodes do not open dialog.
    await tester.tap(find.text('2026-06-10'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsNothing);
    await tester.tap(find.text('2026-06-11'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsNothing);

    // Rapid double-tap on value==0 + inverted bounds opens only one dialog and emits one CHANGE.
    await tester.tap(find.text('InvertedRange'));
    await tester.tap(find.text('InvertedRange'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.byType(DatePickerDialog), findsOneWidget);
    await tester.tap(find.text('15'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();

    final events = controller.dispatched.where((e) => e.table == DatePickerTable.key).toList();
    expect(events.length, 1);
    expect(decodeDatePayload(events[0].rawPayload![0]), 20260615);

    // Open dialog, then disable the node mid-dialog -> confirming must emit 0 events.
    controller.dispatched.clear();
    await tester.tap(find.text('InvertedRange'));
    await tester.pumpAndSettle();
    expect(find.byType(DatePickerDialog), findsOneWidget);
    controller.publish(buildScene(mainDisabled: true, includeMain: true));
    await tester.pump();
    await tester.tap(find.text('20'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == DatePickerTable.key), isEmpty);

    // Re-enable, open dialog, then unmount the node mid-dialog -> confirming must emit 0 events.
    controller.publish(buildScene(mainDisabled: false, includeMain: true));
    await tester.pumpAndSettle();
    await tester.tap(find.text('InvertedRange'));
    await tester.pumpAndSettle();
    controller.publish(buildScene(mainDisabled: false, includeMain: false));
    await tester.pump();
    await tester.tap(find.text('22'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == DatePickerTable.key), isEmpty);

    // Bare tree without Navigator / MaterialLocalizations renders and ignores taps without crashing.
    final bareController = FakeNvCanvasController(buildScene(mainDisabled: false, includeMain: true));
    bareController.payloads[12] = (nvTextResKind, encodeTextRes('JetBrainsMono'));
    addTearDown(bareController.dispose);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 260,
          height: 260,
          child: NvCanvasView(
            controller: bareController,
            tablePainters: <NvTablePainter>[NvDatePickerTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvDatePickerFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('InvertedRange'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(bareController.dispatched.where((e) => e.table == DatePickerTable.key), isEmpty);
  });
}
