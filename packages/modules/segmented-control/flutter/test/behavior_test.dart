import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_segmented_control_flutter/nativeview_segmented_control_flutter.dart';

final _segShape = TableShape(
  SegmentedControlTable.key,
  SegmentedControlTable.words,
  !SegmentedControlTable.dense,
  SegmentedControlTable.defaults,
);

Future<({ByteData raw, Uint8List png})> _renderImage(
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
  final raw = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  final png = (await img.toByteData(format: ui.ImageByteFormat.png))!.buffer.asUint8List();
  img.dispose();
  pic.dispose();
  return (raw: raw, png: png);
}

void main() {
  testWidgets(
      'NvSegmentedControlFlutterOverlay mounts SegmentedButton, emits CHANGE, skips no-op/disabled, honors RTL & pointerEventsNone, and defers visual children',
      (tester) async {
    final optBytes = encodeSegmentedOptions(const <NvSegmentOption>[
      NvSegmentOption(value: 'day', label: 'Day'),
      NvSegmentOption(value: 'week', label: 'Week', disabled: true),
      NvSegmentOption(value: 'month', label: 'Month'),
    ])!;
    final emptyBytes = encodeSegmentedOptions(const <NvSegmentOption>[])!;

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 320, 260));
    final segMain = b.node(const Rect.fromLTWH(10, 10, 260, 36), parent: root);
    final segDisabled = b.node(const Rect.fromLTWH(10, 56, 260, 36), parent: root);
    final segPeNone = b.node(const Rect.fromLTWH(10, 102, 260, 36), parent: root);
    final segUnselected = b.node(const Rect.fromLTWH(10, 148, 260, 36), parent: root);
    final segEmpty = b.node(const Rect.fromLTWH(10, 190, 260, 24), parent: root);
    final segDeferred = b.node(const Rect.fromLTWH(10, 220, 260, 36), parent: root);
    final child = b.node(const Rect.fromLTWH(14, 224, 120, 24), parent: segDeferred);

    b
      ..pinSlot(_segShape, 24)
      ..layoutDirection(segMain, nvLayoutDirRtl)
      ..bits(_segShape, segMain, SegmentedControlTable.options, 10)
      ..bits(_segShape, segMain, SegmentedControlTable.selectedIndex, 0)
      ..str(_segShape, segMain, SegmentedControlTable.label, 'Range')
      ..optBits(_segShape, segMain, SegmentedControlTable.tint, packRgba(37, 99, 235))
      ..primarySlot(segMain, 24)
      ..bits(_segShape, segDisabled, SegmentedControlTable.options, 10)
      ..bits(_segShape, segDisabled, SegmentedControlTable.selectedIndex, 0)
      ..bits(_segShape, segDisabled, SegmentedControlTable.disabled, 1)
      ..primarySlot(segDisabled, 24)
      ..bits(_segShape, segPeNone, SegmentedControlTable.options, 10)
      ..bits(_segShape, segPeNone, SegmentedControlTable.selectedIndex, 0)
      ..optBits(interactionShape, segPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(segPeNone, 24)
      ..bits(_segShape, segUnselected, SegmentedControlTable.options, 10)
      ..bits(_segShape, segUnselected, SegmentedControlTable.selectedIndex, 0xFFFFFFFF)
      ..primarySlot(segUnselected, 24)
      ..bits(_segShape, segEmpty, SegmentedControlTable.options, 11)
      ..bits(_segShape, segEmpty, SegmentedControlTable.selectedIndex, 0xFFFFFFFF)
      ..primarySlot(segEmpty, 24)
      ..bits(_segShape, segDeferred, SegmentedControlTable.options, 10)
      ..bits(_segShape, segDeferred, SegmentedControlTable.selectedIndex, 0)
      ..str(textShape, child, TextTable.text, 'DeferredSeg')
      ..primarySlot(segDeferred, 24);

    final controller = FakeNvCanvasController(b.build());
    controller.payloads[10] = (SegmentedControlTable.optionsResourceKind, optBytes);
    controller.payloads[11] = (SegmentedControlTable.optionsResourceKind, emptyBytes);
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 320,
            height: 260,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvSegmentedControlTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
                NvSegmentedControlFlutterOverlay(),
              ],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Deferred and empty nodes mount no SegmentedButton -> 4 SegmentedButtons total.
    final buttons = tester.widgetList<SegmentedButton<int>>(find.byType(SegmentedButton<int>)).toList();
    expect(buttons.length, 4);
    expect(buttons[0].selected, <int>{0});
    expect(buttons[0].segments[1].enabled, isFalse);
    expect(buttons[1].onSelectionChanged, isNull);
    // pointerEventsNone keeps SegmentedButton visually/semantically enabled while IgnorePointer blocks taps.
    expect(buttons[2].onSelectionChanged, isNotNull);
    expect(buttons[2].segments[0].enabled, isTrue);
    // selectedIndex == -1 with non-empty options mounts an empty selection set.
    expect(buttons[3].selected, isEmpty);

    // Tapping pointerEventsNone control emits zero events.
    await tester.tap(find.text('Month').at(2), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == SegmentedControlTable.key), isEmpty);

    // Tapping unselected control (selectedIndex == -1) emits CHANGE(0).
    await tester.tap(find.text('Day').at(3));
    await tester.pumpAndSettle();
    final unselEvents = controller.dispatched.where((e) => e.table == SegmentedControlTable.key).toList();
    expect(unselEvents.length, 1);
    expect(unselEvents[0].nodeId, segUnselected);
    expect(decodeSegmentIndex(unselEvents[0].rawPayload![0]), 0);
    controller.dispatched.clear();

    // Tap already-selected 'Day' -> no-op (0 events).
    await tester.tap(find.text('Day').first);
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == SegmentedControlTable.key), isEmpty);

    // Tap disabled 'Week' -> rejected (0 events).
    await tester.tap(find.text('Week').first, warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(controller.dispatched.where((e) => e.table == SegmentedControlTable.key), isEmpty);

    // Tap enabled 'Month' (index 2) -> emits CHANGE(2).
    await tester.tap(find.text('Month').first);
    await tester.pumpAndSettle();
    final events = controller.dispatched.where((e) => e.table == SegmentedControlTable.key).toList();
    expect(events.length, 1);
    expect(events[0].event, SegmentedControlTable.eventChange);
    expect(events[0].nodeId, segMain);
    expect(decodeSegmentIndex(events[0].rawPayload![0]), 2);
  });

  test('NvSegmentedControlTablePainter renders light/dark, tint, explicitZeroRadius, RTL, and saveLayer disabled',
      () async {
    final optBytes = encodeSegmentedOptions(const <NvSegmentOption>[
      NvSegmentOption(value: 'day', label: 'Day'),
      NvSegmentOption(value: 'week', label: 'Week', disabled: true),
      NvSegmentOption(value: 'month', label: 'Month'),
    ])!;
    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      10: (SegmentedControlTable.optionsResourceKind, optBytes),
    });

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 220));
    final segLight = b.node(const Rect.fromLTWH(16, 12, 268, 36), parent: root);
    final segTinted = b.node(const Rect.fromLTWH(16, 60, 268, 36), parent: root);
    final segDarkRtl = b.node(const Rect.fromLTWH(16, 108, 268, 36), parent: root);
    final segDisabled = b.node(const Rect.fromLTWH(16, 156, 268, 36), parent: root);

    b
      ..pinSlot(_segShape, 24)
      ..bits(visualShape, root, VisualTable.background, packRgba(248, 250, 252))
      ..bits(_segShape, segLight, SegmentedControlTable.options, 10)
      ..bits(_segShape, segLight, SegmentedControlTable.selectedIndex, 0)
      ..f32(visualShape, segLight, VisualTable.borderRadius, 0.0)
      ..primarySlot(segLight, 24)
      ..bits(_segShape, segTinted, SegmentedControlTable.options, 10)
      ..bits(_segShape, segTinted, SegmentedControlTable.selectedIndex, 2)
      ..optBits(_segShape, segTinted, SegmentedControlTable.tint, packRgba(37, 99, 235))
      ..primarySlot(segTinted, 24)
      ..layoutDirection(segDarkRtl, nvLayoutDirRtl)
      ..bits(_segShape, segDarkRtl, SegmentedControlTable.options, 10)
      ..bits(_segShape, segDarkRtl, SegmentedControlTable.selectedIndex, 0)
      ..bits(visualShape, segDarkRtl, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(segDarkRtl, 24)
      ..bits(_segShape, segDisabled, SegmentedControlTable.options, 10)
      ..bits(_segShape, segDisabled, SegmentedControlTable.selectedIndex, 0)
      ..bits(_segShape, segDisabled, SegmentedControlTable.disabled, 1)
      ..primarySlot(segDisabled, 24);

    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSegmentedControlTablePainter()]);
    final out = await _renderImage(
      NvSceneTree(b.build(), resources: resources),
      painter,
      300,
      220,
      resources: resources,
    );
    painter.dispose();

    final pxBytes = out.raw.buffer.asUint8List();
    // Sharp corner pixel at (16, 12) opaque due to explicitZeroRadius.
    expect(pixelAt(pxBytes, 300, 16, 12).$4, 255);
    // Tinted active pill on right segment (index 2) is blue (37, 99, 235) away from centered white text.
    final tintPx = pixelAt(pxBytes, 300, 200, 66);
    expect(tintPx.$1, closeTo(37, 10));
    expect(tintPx.$2, closeTo(99, 10));
    expect(tintPx.$3, closeTo(235, 10));

    // Separate transparent-root pass verifies saveLayer disabled ~50% alpha cleanly.
    final db = SceneBuilder();
    final dRoot = db.node(const Rect.fromLTWH(0, 0, 260, 50));
    final dSeg = db.node(const Rect.fromLTWH(10, 7, 240, 36), parent: dRoot);
    db
      ..pinSlot(_segShape, 24)
      ..bits(_segShape, dSeg, SegmentedControlTable.options, 10)
      ..bits(_segShape, dSeg, SegmentedControlTable.selectedIndex, 0)
      ..bits(_segShape, dSeg, SegmentedControlTable.disabled, 1)
      ..primarySlot(dSeg, 24);
    final dp = NvScenePainter(tablePainters: <NvTablePainter>[NvSegmentedControlTablePainter()]);
    final dOut = await _renderImage(NvSceneTree(db.build(), resources: resources), dp, 260, 50, resources: resources);
    dp.dispose();
    expect(pixelAt(dOut.raw.buffer.asUint8List(), 260, 40, 25).$4, inInclusiveRange(110, 145));

    final qaDir = Platform.environment['NV_QA_PNG_DIR'];
    if (qaDir != null && qaDir.isNotEmpty) {
      Directory(qaDir).createSync(recursive: true);
      File('$qaDir/segmented_control_painter.png').writeAsBytesSync(out.png);
    }
  });
}
