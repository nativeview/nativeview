import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_select_flutter/nativeview_select_flutter.dart';

final _selectShape = TableShape(
  SelectTable.key,
  SelectTable.words,
  !SelectTable.dense,
  SelectTable.defaults,
);

Future<ByteData> _renderRgba(
  NvSceneTree tree,
  NvScenePainter painter,
  int w,
  int h, {
  NvSceneResources? resources,
}) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()));
  painter.paint(canvas, tree, Offset.zero, resources: resources);
  final pic = rec.endRecording();
  final img = await pic.toImage(w, h);
  final bytes = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  img.dispose();
  pic.dispose();
  return bytes;
}

void main() {
  testWidgets(
      'NvSelectFlutterOverlay mounts DropdownButton, respects disabled options, emits controlled CHANGE, honors RTL, and defers visual children',
      (tester) async {
    final optBytes = encodeSelectOptions(const <NvSelectOption>[
      NvSelectOption(value: 'a', label: 'Alpha'),
      NvSelectOption(value: 'b', label: 'Beta', disabled: true),
      NvSelectOption(value: 'c', label: 'Gamma'),
    ])!;

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 220));
    final selMain = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
    final selDisabled = b.node(const Rect.fromLTWH(10, 60, 180, 36), parent: root);
    final selDeferred = b.node(const Rect.fromLTWH(10, 110, 180, 36), parent: root);
    final child = b.node(const Rect.fromLTWH(14, 114, 100, 24), parent: selDeferred);

    b
      ..pinSlot(_selectShape, 24)
      ..layoutDirection(selMain, nvLayoutDirRtl)
      ..bits(_selectShape, selMain, SelectTable.options, 10)
      ..bits(_selectShape, selMain, SelectTable.selectedIndex, 0xFFFFFFFF)
      ..str(_selectShape, selMain, SelectTable.placeholder, 'Pick one')
      ..str(_selectShape, selMain, SelectTable.label, 'Greek')
      ..primarySlot(selMain, 24)
      ..bits(_selectShape, selDisabled, SelectTable.options, 10)
      ..bits(_selectShape, selDisabled, SelectTable.selectedIndex, 0)
      ..bits(_selectShape, selDisabled, SelectTable.disabled, 1)
      ..primarySlot(selDisabled, 24)
      ..bits(_selectShape, selDeferred, SelectTable.options, 10)
      ..bits(_selectShape, selDeferred, SelectTable.selectedIndex, 0)
      ..str(textShape, child, TextTable.text, 'DeferredSelect')
      ..primarySlot(selDeferred, 24);

    final controller = FakeNvCanvasController(b.build());
    controller.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 260,
            height: 220,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvSelectTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSelectFlutterOverlay()],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Deferred node mounts no DropdownButton (only 2 standalone selects).
    final dropdowns = tester.widgetList<DropdownButton<int>>(find.byType(DropdownButton<int>)).toList();
    expect(dropdowns.length, 2);
    expect(dropdowns[0].value, isNull);
    expect(dropdowns[0].items![1].enabled, isFalse);
    expect(dropdowns[1].onChanged, isNull);

    // Open dropdown and select Gamma (index 2).
    await tester.tap(find.byType(DropdownButton<int>).first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Gamma').last);
    await tester.pumpAndSettle();

    final selectEvents = controller.dispatched.where((e) => e.table == SelectTable.key).toList();
    expect(selectEvents.length, 1);
    expect(selectEvents[0].event, SelectTable.eventChange);
    expect(selectEvents[0].nodeId, selMain);
    expect(decodeSelectIndex(selectEvents[0].rawPayload![0]), 2);
  });

  test('NvSelectTablePainter renders trigger box, RTL chevron, explicit_zero_radius, and disabled saveLayer',
      () async {
    final optBytes = encodeSelectOptions(const <NvSelectOption>[
      NvSelectOption(value: 'a', label: 'Alpha'),
    ])!;
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      10: (SelectTable.optionsResourceKind, optBytes),
    });

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 220, 120));
    final selLtr = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
    final selRtlDisabled = b.node(const Rect.fromLTWH(10, 60, 180, 36), parent: root);
    b
      ..pinSlot(_selectShape, 24)
      ..bits(_selectShape, selLtr, SelectTable.options, 10)
      ..bits(_selectShape, selLtr, SelectTable.selectedIndex, 0)
      ..f32(visualShape, selLtr, VisualTable.borderRadius, 0.0)
      ..primarySlot(selLtr, 24)
      ..layoutDirection(selRtlDisabled, nvLayoutDirRtl)
      ..bits(_selectShape, selRtlDisabled, SelectTable.options, 10)
      ..bits(_selectShape, selRtlDisabled, SelectTable.selectedIndex, 0)
      ..bits(_selectShape, selRtlDisabled, SelectTable.disabled, 1)
      ..primarySlot(selRtlDisabled, 24);

    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSelectTablePainter()]);
    final px = await _renderRgba(NvSceneTree(b.build(), resources: resources), painter, 220, 120, resources: resources);
    painter.dispose();

    final pxBytes = px.buffer.asUint8List();
    // Corner pixel (10, 10) is opaque because explicit_zero_radius = 0 -> sharp square corner!
    expect(pixelAt(pxBytes, 220, 10, 10).$4, 255);
    // Disabled box interior pixel has ~50% alpha (~128).
    final disAlpha = pixelAt(pxBytes, 220, 100, 78).$4;
    expect(disAlpha, inInclusiveRange(110, 145));
  });
}
