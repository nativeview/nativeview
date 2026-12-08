import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_stepper_flutter/nativeview_stepper_flutter.dart';

final _stepperShape = TableShape(
  StepperTable.key,
  StepperTable.words,
  !StepperTable.dense,
  StepperTable.defaults,
);

int _f32Bits(double v) => encodeStepperValue(v);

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
      'NvStepperFlutterOverlay renders split pill, enforces boundaries, emits CHANGE+COMMIT, honors ownsNativePointer, and renders QA PNG',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 380, 240));
    final stLightMid = b.node(const Rect.fromLTWH(16, 16, 94, 32), parent: root);
    final stLightMin = b.node(const Rect.fromLTWH(130, 16, 94, 32), parent: root);
    final stLightMax = b.node(const Rect.fromLTWH(244, 16, 94, 32), parent: root);
    final stLightDis = b.node(const Rect.fromLTWH(16, 64, 94, 32), parent: root);
    final stDarkMid = b.node(const Rect.fromLTWH(16, 132, 94, 32), parent: root);
    final stDarkMin = b.node(const Rect.fromLTWH(130, 132, 94, 32), parent: root);
    final stDarkTint = b.node(const Rect.fromLTWH(244, 132, 94, 32), parent: root);
    final stDarkDis = b.node(const Rect.fromLTWH(16, 180, 94, 32), parent: root);

    b
      ..pinSlot(_stepperShape, 24)
      // Light middle (5 in 0..10)
      ..bits(_stepperShape, stLightMid, StepperTable.value, _f32Bits(5.0))
      ..bits(_stepperShape, stLightMid, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stLightMid, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stLightMid, StepperTable.step, _f32Bits(2.5))
      ..str(_stepperShape, stLightMid, StepperTable.label, 'Qty')
      ..bits(visualShape, stLightMid, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(stLightMid, 24)
      // Light at min (0 in 0..10, no wrap -> minus disabled)
      ..bits(_stepperShape, stLightMin, StepperTable.value, _f32Bits(0.0))
      ..bits(_stepperShape, stLightMin, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stLightMin, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stLightMin, StepperTable.step, _f32Bits(1.0))
      ..bits(visualShape, stLightMin, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(stLightMin, 24)
      // Light at max (10 in 0..10, no wrap -> plus disabled)
      ..bits(_stepperShape, stLightMax, StepperTable.value, _f32Bits(10.0))
      ..bits(_stepperShape, stLightMax, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stLightMax, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stLightMax, StepperTable.step, _f32Bits(1.0))
      ..bits(visualShape, stLightMax, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(stLightMax, 24)
      // Light disabled
      ..bits(_stepperShape, stLightDis, StepperTable.value, _f32Bits(5.0))
      ..bits(_stepperShape, stLightDis, StepperTable.disabled, 1)
      ..bits(visualShape, stLightDis, VisualTable.colorScheme, NvColorSchemeHint.light)
      ..primarySlot(stLightDis, 24)
      // Dark middle
      ..bits(_stepperShape, stDarkMid, StepperTable.value, _f32Bits(5.0))
      ..bits(_stepperShape, stDarkMid, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stDarkMid, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stDarkMid, StepperTable.step, _f32Bits(1.0))
      ..bits(visualShape, stDarkMid, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(stDarkMid, 24)
      // Dark at min
      ..bits(_stepperShape, stDarkMin, StepperTable.value, _f32Bits(0.0))
      ..bits(_stepperShape, stDarkMin, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stDarkMin, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stDarkMin, StepperTable.step, _f32Bits(1.0))
      ..bits(visualShape, stDarkMin, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(stDarkMin, 24)
      // Dark tinted
      ..bits(_stepperShape, stDarkTint, StepperTable.value, _f32Bits(5.0))
      ..bits(_stepperShape, stDarkTint, StepperTable.min, _f32Bits(0.0))
      ..bits(_stepperShape, stDarkTint, StepperTable.max, _f32Bits(10.0))
      ..bits(_stepperShape, stDarkTint, StepperTable.step, _f32Bits(1.0))
      ..optBits(_stepperShape, stDarkTint, StepperTable.tint, 0xFFF6823B)
      ..bits(visualShape, stDarkTint, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(stDarkTint, 24)
      // Dark disabled
      ..bits(_stepperShape, stDarkDis, StepperTable.value, _f32Bits(5.0))
      ..bits(_stepperShape, stDarkDis, StepperTable.disabled, 1)
      ..bits(visualShape, stDarkDis, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(stDarkDis, 24);

    final tree = b.tree();
    const overlay = NvStepperFlutterOverlay();

    final captured = captureTableOverlays(tree, const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay]);
    expect(captured.nativePointerNodeIds.contains(stLightMid), isTrue);
    expect(captured.nativePointerNodeIds.contains(stLightDis), isFalse);

    await tester.runAsync(() async {
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvStepperTablePainter()]);
      final rgba = await _renderRgba(tree, painter, 380, 240);
      painter.dispose();
      expect(rgba.buffer.asUint8List().any((byte) => byte != 0), isTrue);
    });

    final controller = FakeNvCanvasController(b.build());
    addTearDown(controller.dispose);
    final boundaryKey = GlobalKey();
    tester.view.physicalSize = const Size(760, 480);
    tester.view.devicePixelRatio = 2.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        debugShowCheckedModeBanner: false,
        home: Scaffold(
          backgroundColor: const Color(0xFFF8FAFC),
          body: RepaintBoundary(
            key: boundaryKey,
            child: Stack(
              children: <Widget>[
                const Positioned(
                  left: 0,
                  top: 112,
                  right: 0,
                  bottom: 0,
                  child: ColoredBox(color: Color(0xFF0F172A)),
                ),
                SizedBox(
                  width: 380,
                  height: 240,
                  child: NvCanvasView(
                    controller: controller,
                    tablePainters: <NvTablePainter>[NvStepperTablePainter()],
                    overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final qaPath = Platform.environment['NV_QA_STEPPER_PNG'];
    if (qaPath != null && qaPath.isNotEmpty) {
      await tester.runAsync(() async {
        final boundary = boundaryKey.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        final img = await boundary.toImage(pixelRatio: 2.0);
        final bytes = await img.toByteData(format: ui.ImageByteFormat.png);
        File(qaPath).writeAsBytesSync(bytes!.buffer.asUint8List());
        img.dispose();
      });
    }

    // Tap increment half of first stepper (stLightMid at x=16..110, y=16..48 -> plus half center ~(86, 32)).
    await tester.tapAt(const Offset(86, 32));
    await tester.pumpAndSettle();

    final evs = controller.dispatched.where((e) => e.table == StepperTable.key).toList();
    expect(evs, hasLength(2));
    expect(evs[0].event, StepperTable.eventChange);
    expect(evs[1].event, StepperTable.eventCommit);
    expect(decodeStepperValue(evs[0].rawPayload![0]), 7.5);
    expect(decodeStepperValue(evs[1].rawPayload![0]), 7.5);

    // Tap decrement half of stLightMin (at min 0.0 -> disabled -> emits zero events).
    controller.dispatched.clear();
    await tester.tapAt(const Offset(150, 32));
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == StepperTable.key), isEmpty);
  });
}
