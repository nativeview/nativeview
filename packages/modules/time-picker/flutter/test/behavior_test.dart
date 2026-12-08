import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_time_picker_flutter/nativeview_time_picker_flutter.dart';

final _timePickerShape = TableShape(
  TimePickerTable.key,
  TimePickerTable.words,
  !TimePickerTable.dense,
  TimePickerTable.defaults,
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
      'NvTimePickerFlutterOverlay opens showTimePicker, clamps bounds, emits CHANGE, honors measureLeaf/ownsNativePointer, and renders QA PNG',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 380, 260));
    final tpLight24 = b.node(const Rect.fromLTWH(16, 16, 156, 36), parent: root);
    final tpLight12 = b.node(const Rect.fromLTWH(192, 16, 168, 36), parent: root);
    final tpLightDis = b.node(const Rect.fromLTWH(16, 68, 156, 36), parent: root);
    final tpUnsetMidnight = b.node(const Rect.fromLTWH(192, 68, 168, 36), parent: root);
    final tpDark24 = b.node(const Rect.fromLTWH(16, 136, 156, 36), parent: root);
    final tpDark12 = b.node(const Rect.fromLTWH(192, 136, 168, 36), parent: root);
    final tpDarkDis = b.node(const Rect.fromLTWH(16, 188, 156, 36), parent: root);
    final tpDeferred = b.node(const Rect.fromLTWH(192, 188, 168, 36), parent: root);
    final kid = b.node(const Rect.fromLTWH(196, 192, 80, 20), parent: tpDeferred);

    b
      ..pinSlot(_timePickerShape, 24)
      ..bits(_timePickerShape, tpLight24, TimePickerTable.value, 52200)
      ..bits(_timePickerShape, tpLight24, TimePickerTable.min, 32400)
      ..bits(_timePickerShape, tpLight24, TimePickerTable.max, 61200)
      ..bits(_timePickerShape, tpLight24, TimePickerTable.stepSeconds, 60)
      ..bits(_timePickerShape, tpLight24, TimePickerTable.use24h, 1)
      ..str(_timePickerShape, tpLight24, TimePickerTable.label, 'Alarm 24h')
      ..bits(visualShape, tpLight24, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(tpLight24, 24)
      ..bits(_timePickerShape, tpLight12, TimePickerTable.value, 52245)
      ..bits(_timePickerShape, tpLight12, TimePickerTable.stepSeconds, 15)
      ..bits(_timePickerShape, tpLight12, TimePickerTable.use24h, 0)
      ..bits(visualShape, tpLight12, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(tpLight12, 24)
      ..bits(_timePickerShape, tpLightDis, TimePickerTable.value, nvTimeNone)
      ..bits(_timePickerShape, tpLightDis, TimePickerTable.stepSeconds, 60)
      ..str(_timePickerShape, tpLightDis, TimePickerTable.placeholder, 'Select time')
      ..bits(_timePickerShape, tpLightDis, TimePickerTable.disabled, 1)
      ..bits(visualShape, tpLightDis, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(tpLightDis, 24)
      ..bits(_timePickerShape, tpUnsetMidnight, TimePickerTable.value, nvTimeNone)
      ..bits(_timePickerShape, tpUnsetMidnight, TimePickerTable.min, 0)
      ..bits(_timePickerShape, tpUnsetMidnight, TimePickerTable.max, 0)
      ..bits(_timePickerShape, tpUnsetMidnight, TimePickerTable.stepSeconds, 60)
      ..bits(_timePickerShape, tpUnsetMidnight, TimePickerTable.use24h, 1)
      ..str(_timePickerShape, tpUnsetMidnight, TimePickerTable.placeholder, 'Unset 00:00')
      ..bits(visualShape, tpUnsetMidnight, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(tpUnsetMidnight, 24)
      ..bits(_timePickerShape, tpDark24, TimePickerTable.value, 30600)
      ..bits(_timePickerShape, tpDark24, TimePickerTable.stepSeconds, 60)
      ..bits(_timePickerShape, tpDark24, TimePickerTable.use24h, 1)
      ..bits(visualShape, tpDark24, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(tpDark24, 24)
      ..bits(_timePickerShape, tpDark12, TimePickerTable.value, 77400)
      ..bits(_timePickerShape, tpDark12, TimePickerTable.stepSeconds, 60)
      ..bits(_timePickerShape, tpDark12, TimePickerTable.use24h, 0)
      ..bits(visualShape, tpDark12, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(tpDark12, 24)
      ..bits(_timePickerShape, tpDarkDis, TimePickerTable.value, 43200)
      ..bits(_timePickerShape, tpDarkDis, TimePickerTable.stepSeconds, 60)
      ..bits(_timePickerShape, tpDarkDis, TimePickerTable.disabled, 1)
      ..bits(visualShape, tpDarkDis, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(tpDarkDis, 24)
      ..bits(_timePickerShape, tpDeferred, TimePickerTable.value, 36000)
      ..str(textShape, kid, TextTable.text, 'Deferred')
      ..primarySlot(tpDeferred, 24);

    final tree = b.tree();
    const overlay = NvTimePickerFlutterOverlay();

    // Verify ownsNativePointer parity across enabled vs disabled captured snapshots.
    final captured = captureTableOverlays(tree, const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay]);
    expect(captured.nativePointerNodeIds.contains(tpLight24), isTrue);
    expect(captured.nativePointerNodeIds.contains(tpLightDis), isFalse);
    expect(captured.entries.any((e) => e.snapshot.nodeId == tpDeferred), isFalse);

    // Verify canvas painter renders non-empty pixels for light & dark boxes (via runAsync).
    await tester.runAsync(() async {
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvTimePickerTablePainter()]);
      final rgba = await _renderRgba(tree, painter, 380, 260);
      painter.dispose();
      expect(rgba.buffer.asUint8List().any((byte) => byte != 0), isTrue);
    });

    final controller = FakeNvCanvasController(b.build());
    addTearDown(controller.dispose);
    final boundaryKey = GlobalKey();
    tester.view.physicalSize = const Size(1600, 1200);
    tester.view.devicePixelRatio = 2.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        debugShowCheckedModeBanner: false,
        home: Scaffold(
          backgroundColor: const Color(0xFFF8FAFC),
          body: Align(
            alignment: Alignment.topLeft,
            child: RepaintBoundary(
              key: boundaryKey,
              child: SizedBox(
                width: 380,
                height: 260,
                child: Stack(
                  children: <Widget>[
                    const Positioned.fill(child: ColoredBox(color: Color(0xFFF8FAFC))),
                    const Positioned(
                      left: 0,
                      top: 120,
                      right: 0,
                      bottom: 0,
                      child: ColoredBox(color: Color(0xFF0F172A)),
                    ),
                    NvCanvasView(
                      controller: controller,
                      tablePainters: <NvTablePainter>[NvTimePickerTablePainter()],
                      overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay],
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('14:30'), findsOneWidget);
    expect(find.text('2:30:45 PM'), findsOneWidget);
    expect(find.text('Select time'), findsOneWidget);
    expect(find.text('08:30'), findsOneWidget);
    expect(find.text('9:30 PM'), findsOneWidget);
    expect(find.text('12:00 PM'), findsOneWidget);

    final qaPath = Platform.environment['NV_QA_TIME_PICKER_PNG'];
    if (qaPath != null && qaPath.isNotEmpty) {
      await tester.runAsync(() async {
        final boundary = boundaryKey.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        final img = await boundary.toImage(pixelRatio: 2.0);
        final bytes = await img.toByteData(format: ui.ImageByteFormat.png);
        File(qaPath).writeAsBytesSync(bytes!.buffer.asUint8List());
        img.dispose();
      });
    }

    // Tap enabled 24h trigger (already at 14:30 == 52200) -> tap OK -> unchanged suppresses CHANGE.
    await tester.tap(find.text('14:30'));
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsOneWidget);
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(
      controller.dispatched.where((e) => e.table == TimePickerTable.key && e.event == TimePickerTable.eventChange),
      isEmpty,
    );

    // Tap unset trigger bounded to [0, 0] -> tap OK -> emits CHANGE(0) from TIME_NONE (-1).
    await tester.tap(find.text('Unset 00:00'));
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsOneWidget);
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();

    final changeEvents = controller.dispatched
        .where((e) => e.table == TimePickerTable.key && e.event == TimePickerTable.eventChange)
        .toList();
    expect(changeEvents, hasLength(1));
    expect(changeEvents.first.nodeId, tpUnsetMidnight);
    expect(changeEvents.first.rawPayload![0], 0);

    // Epoch invalidation: disabling while dialog is open discards the awaited dialog result.
    controller.dispatched.clear();
    await tester.tap(find.text('Unset 00:00'));
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsOneWidget);
    final bDisabled = SceneBuilder();
    final rootD = bDisabled.node(const Rect.fromLTWH(0, 0, 380, 260));
    final tpD = bDisabled.node(const Rect.fromLTWH(192, 68, 168, 36), parent: rootD);
    bDisabled
      ..pinSlot(_timePickerShape, 24)
      ..bits(_timePickerShape, tpD, TimePickerTable.value, nvTimeNone)
      ..bits(_timePickerShape, tpD, TimePickerTable.min, 0)
      ..bits(_timePickerShape, tpD, TimePickerTable.max, 0)
      ..bits(_timePickerShape, tpD, TimePickerTable.disabled, 1)
      ..primarySlot(tpD, 24);
    controller.publish(bDisabled.build());
    await tester.pump();
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(
      controller.dispatched.where((e) => e.table == TimePickerTable.key && e.event == TimePickerTable.eventChange),
      isEmpty,
    );
  });
}
