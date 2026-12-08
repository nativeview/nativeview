import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_button_dart/nativeview_button_dart.dart';
import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_color_picker_dart/nativeview_color_picker_dart.dart';
import 'package:nativeview_date_picker_dart/nativeview_date_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_progress_dart/nativeview_progress_dart.dart';
import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';
import 'package:nativeview_select_dart/nativeview_select_dart.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';
import 'package:nativeview_time_picker_dart/nativeview_time_picker_dart.dart';
import 'package:nativeview_toggle_dart/nativeview_toggle_dart.dart';

String? _findLib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty && File(fromEnv).existsSync()) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      final path = '${dir.path}/target/debug/$name';
      return File(path).existsSync() ? path : null;
    }
  }
  return null;
}

void main() {
  test('all 11 standard Flutter control overlays implement measureLeaf, defer on visual children, and enforce ownsNativePointer', () {
    final overlays = standardFlutterOverlays();
    final expectedKeys = <Key64>{
      ButtonTable.key,
      ToggleTable.key,
      ProgressTable.key,
      CheckboxTable.key,
      SliderTable.key,
      SelectTable.key,
      DatePickerTable.key,
      TimePickerTable.key,
      StepperTable.key,
      SegmentedControlTable.key,
      ColorPickerTable.key,
    };
    NvLeafMeasureSize textMeasurer(String text, {required double fontSize, int fontWeight = 400, double maxWidth = double.infinity}) =>
        NvLeafMeasureSize(text.length * fontSize * 0.6, fontSize * 1.2);

    final bare = NvLeafMeasureInput(
      availWidthKind: nvAvailSpaceMaxContent,
      availHeightKind: nvAvailSpaceMaxContent,
      fontSize: 14.0,
      fontWeight: 400,
    );
    final withKids = NvLeafMeasureInput(
      flags: nvLeafMeasureHasVisualChildren,
      availWidthKind: nvAvailSpaceMaxContent,
      availHeightKind: nvAvailSpaceMaxContent,
    );

    final measuredKeys = <Key64>{};
    for (final ov in overlays) {
      if (!expectedKeys.contains(ov.tableKey)) continue;
      expect(ov.hasLeafMeasurer, isTrue, reason: '${ov.runtimeType} must enable hasLeafMeasurer');
      final sz = ov.measureLeaf(bare, textMeasurer);
      expect(sz, isNotNull, reason: '${ov.runtimeType} must return non-null intrinsic Size');
      expect(sz!.width, greaterThan(0.0), reason: '${ov.runtimeType} width > 0');
      expect(sz.height, greaterThan(0.0), reason: '${ov.runtimeType} height > 0');
      expect(ov.measureLeaf(withKids, textMeasurer), isNull,
          reason: '${ov.runtimeType} must defer (null) when hasVisualChildren is set');
      measuredKeys.add(ov.tableKey);
    }
    expect(measuredKeys, expectedKeys);

    // Verify ownsNativePointer on TimePicker & Stepper overlays (enabled vs disabled).
    const tpOverlay = NvTimePickerFlutterOverlay();
    const stOverlay = NvStepperFlutterOverlay();
    const emptyText = NvTextStyle(fontSize: 14.0, fontWeight: 400, color: 0xFFFFFFFF);
    final tpEnabled = NvTimePickerOverlaySnapshot(
      nodeId: 1,
      rect: const Rect.fromLTWH(0, 0, 156, 36),
      textStyle: emptyText,
      visible: true,
      disabled: false,
      zOrder: 0,
      value: 52200,
      min: nvTimeNone,
      max: nvTimeNone,
      stepSeconds: 60,
      use24h: true,
      placeholder: '',
      label: '',
      isRtl: false,
      style: resolveTimePickerStyle(),
      fontSize: 14.0,
      fontWeight: 400,
      pointerEventsNone: false,
      a11yLabel: '',
      a11yHint: '',
    );
    final tpDisabled = NvTimePickerOverlaySnapshot(
      nodeId: 2,
      rect: const Rect.fromLTWH(0, 0, 156, 36),
      textStyle: emptyText,
      visible: true,
      disabled: true,
      zOrder: 0,
      value: 52200,
      min: nvTimeNone,
      max: nvTimeNone,
      stepSeconds: 60,
      use24h: true,
      placeholder: '',
      label: '',
      isRtl: false,
      style: resolveTimePickerStyle(disabled: true),
      fontSize: 14.0,
      fontWeight: 400,
      pointerEventsNone: false,
      a11yLabel: '',
      a11yHint: '',
    );
    expect(tpOverlay.ownsNativePointer(tpEnabled), isTrue);
    expect(tpOverlay.ownsNativePointer(tpDisabled), isFalse);

    final stEnabled = NvStepperOverlaySnapshot(
      nodeId: 3,
      rect: const Rect.fromLTWH(0, 0, 94, 32),
      textStyle: emptyText,
      visible: true,
      disabled: false,
      zOrder: 0,
      value: 5.0,
      min: 0.0,
      max: 10.0,
      step: 1.0,
      wraps: false,
      label: '',
      isRtl: false,
      style: resolveStepperStyle(),
      pointerEventsNone: false,
      a11yLabel: '',
      a11yHint: '',
    );
    final stDisabled = NvStepperOverlaySnapshot(
      nodeId: 4,
      rect: const Rect.fromLTWH(0, 0, 94, 32),
      textStyle: emptyText,
      visible: true,
      disabled: true,
      zOrder: 0,
      value: 5.0,
      min: 0.0,
      max: 10.0,
      step: 1.0,
      wraps: false,
      label: '',
      isRtl: false,
      style: resolveStepperStyle(disabled: true),
      pointerEventsNone: false,
      a11yLabel: '',
      a11yHint: '',
    );
    expect(stOverlay.ownsNativePointer(stEnabled), isTrue);
    expect(stOverlay.ownsNativePointer(stDisabled), isFalse);

    // Row-level SceneBuilder / captureTableOverlays checks for degenerate stepper (min == max),
    // visible: false, pointerEventsNone: true, and visualChildren deferral (capture == null).
    final tpShape = TableShape(
      TimePickerTable.key, TimePickerTable.words, !TimePickerTable.dense, TimePickerTable.defaults);
    final stShape = TableShape(
      StepperTable.key, StepperTable.words, !StepperTable.dense, StepperTable.defaults);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 400, 300));
    final stDeg = b.node(const Rect.fromLTWH(10, 10, 94, 32), parent: root);
    final stHidden = b.node(const Rect.fromLTWH(10, 50, 94, 32), parent: root);
    final stPeNone = b.node(const Rect.fromLTWH(10, 90, 94, 32), parent: root);
    final stWithKids = b.node(const Rect.fromLTWH(10, 130, 94, 32), parent: root);
    final stKid = b.node(const Rect.fromLTWH(14, 134, 40, 20), parent: stWithKids);
    final tpHidden = b.node(const Rect.fromLTWH(120, 10, 156, 36), parent: root);
    final tpPeNone = b.node(const Rect.fromLTWH(120, 56, 156, 36), parent: root);
    final tpWithKids = b.node(const Rect.fromLTWH(120, 102, 156, 36), parent: root);
    final tpKid = b.node(const Rect.fromLTWH(124, 106, 40, 20), parent: tpWithKids);

    b
      ..pinSlot(tpShape, 24)
      ..pinSlot(stShape, 25)
      ..bits(stShape, stDeg, StepperTable.value, encodeStepperValue(5.0))
      ..bits(stShape, stDeg, StepperTable.min, encodeStepperValue(5.0))
      ..bits(stShape, stDeg, StepperTable.max, encodeStepperValue(5.0))
      ..bits(stShape, stDeg, StepperTable.wraps, 1)
      ..primarySlot(stDeg, 25)
      ..bits(stShape, stHidden, StepperTable.value, encodeStepperValue(5.0))
      ..bits(visualShape, stHidden, VisualTable.visibility, NvVisibility.hidden)
      ..primarySlot(stHidden, 25)
      ..bits(stShape, stPeNone, StepperTable.value, encodeStepperValue(5.0))
      ..optBits(interactionShape, stPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(stPeNone, 25)
      ..bits(stShape, stWithKids, StepperTable.value, encodeStepperValue(5.0))
      ..str(textShape, stKid, TextTable.text, 'Kid')
      ..primarySlot(stWithKids, 25)
      ..bits(tpShape, tpHidden, TimePickerTable.value, 52200)
      ..bits(visualShape, tpHidden, VisualTable.visibility, NvVisibility.hidden)
      ..primarySlot(tpHidden, 24)
      ..bits(tpShape, tpPeNone, TimePickerTable.value, 52200)
      ..optBits(interactionShape, tpPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(tpPeNone, 24)
      ..bits(tpShape, tpWithKids, TimePickerTable.value, 52200)
      ..str(textShape, tpKid, TextTable.text, 'Kid')
      ..primarySlot(tpWithKids, 24);

    final captured = captureTableOverlays(b.tree(), overlays);
    expect(captured.nativePointerNodeIds.contains(stDeg), isFalse,
        reason: 'degenerate stepper (min == max) must not own native pointer');
    expect(captured.nativePointerNodeIds.contains(stHidden), isFalse,
        reason: 'hidden stepper must not own native pointer');
    expect(captured.nativePointerNodeIds.contains(stPeNone), isFalse,
        reason: 'pointerEvents:none stepper must not own native pointer');
    expect(captured.nativePointerNodeIds.contains(tpHidden), isFalse,
        reason: 'hidden time-picker must not own native pointer');
    expect(captured.nativePointerNodeIds.contains(tpPeNone), isFalse,
        reason: 'pointerEvents:none time-picker must not own native pointer');
    expect(captured.entries.any((e) => e.snapshot.nodeId == stWithKids), isFalse,
        reason: 'stepper with visual children must defer (capture == null)');
    expect(captured.entries.any((e) => e.snapshot.nodeId == tpWithKids), isFalse,
        reason: 'time-picker with visual children must defer (capture == null)');
  });

  testWidgets('live Kitchen Sink Forms: all 9 native controls receive non-zero frames via set_leaf_measurer', (tester) async {
    final rtPath = _findLib('NV_RUNTIME_LIB', 'nv_runtime');
    final ksPath = _findLib('NV_KITCHEN_SINK_LIB', 'nativeview_example_kitchen_sink');
    if (rtPath == null || ksPath == null) {
      markTestSkipped('libnv_runtime / libnativeview_example_kitchen_sink not built');
      return;
    }

    final overlays = standardFlutterOverlays();
    final c = NvCanvasController.open(
      runtimeLibrary: rtPath,
      app: ffi.DynamicLibrary.open(ksPath),
      overlays: overlays,
    );
    addTearDown(c.dispose);

    c.setViewport(const Size(960, 1400), 1.0);
    c.tick(0.0);

    // Navigate Kitchen Sink to Forms section.
    int? formsNode;
    c.withTree((t) {
      final text = t.s.findTable(TextTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (!t.s.isLive(i)) continue;
        final r = t.s.rowOf(text, i);
        if (r >= 0 && t.s.str(text!, r, TextTable.text) == 'Forms') {
          formsNode = t.s.nodeId(i);
          break;
        }
      }
    });
    expect(formsNode, isNotNull);
    c.dispatch(<RuntimeEvent>[RuntimeEvent.press(formsNode!, 40, 40)]);
    c.tick(0.0);

    final controlTables = <(String, Key64)>[
      ('nv.button', ButtonTable.key),
      ('nv.toggle', ToggleTable.key),
      ('nv.progress', ProgressTable.key),
      ('nv.checkbox', CheckboxTable.key),
      ('nv.slider', SliderTable.key),
      ('nv.select', SelectTable.key),
      ('nv.date_picker', DatePickerTable.key),
      ('nv.segmented_control', SegmentedControlTable.key),
      ('nv.color_picker', ColorPickerTable.key),
    ];

    c.withTree((t) {
      for (final (name, key) in controlTables) {
        final tbl = t.s.findTable(key);
        expect(tbl, isNotNull, reason: 'Kitchen Sink Forms must publish $name');
        var standaloneCount = 0;
        for (var r = 0; r < tbl!.rowCount; r++) {
          final owner = tbl.owner(r);
          if (owner == null) continue;
          final idx = t.s.indexOf(owner);
          if (idx < 0 || !t.s.isLive(idx)) continue;
          var hasVisualKid = false;
          for (final kid in t.s.children(idx)) {
            final ki = t.s.indexOf(kid);
            if (ki > 0 && !t.isDisplayNone(ki)) {
              hasVisualKid = true;
              break;
            }
          }
          if (hasVisualKid) continue;
          standaloneCount++;
          final rect = t.rectOf(idx);
          expect(rect.width, greaterThan(0.0), reason: '$name node $owner must have non-zero width');
          expect(rect.height, greaterThan(0.0), reason: '$name node $owner must have non-zero height');
        }
        expect(standaloneCount, greaterThan(0), reason: 'Kitchen Sink Forms must contain standalone $name');
      }
    });

    // Mount live NvCanvasView with all standard Flutter overlays + painters, scroll to the 9 native
    // controls card, verify overlays mount cleanly, and optionally capture PNG for visual QA.
    final boundaryKey = GlobalKey();
    tester.view.physicalSize = const Size(960, 1400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true),
      home: Scaffold(
        body: RepaintBoundary(
          key: boundaryKey,
          child: SizedBox(
            width: 960,
            height: 1400,
            child: NvCanvasView(
              controller: c,
              tablePainters: standardFlutterTablePainters(),
              layerPainters: standardFlutterLayerPainters(),
              overlays: overlays,
            ),
          ),
        ),
      ),
    ));
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }

    // Scroll Forms content container down to bring Native OS Controls into view.
    final (scroller, targetY) = c.withTree((t) {
      var scrollId = 0;
      var bestOverflow = 50.0;
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (!t.s.isLive(i) || !t.isScrollContainer(i) || t.isDisplayNone(i)) continue;
        final overflow = t.contentSize(i).height - t.rectOf(i).height;
        if (overflow > bestOverflow) {
          bestOverflow = overflow;
          scrollId = t.s.nodeId(i);
        }
      }
      var y = 0.0;
      final btnTbl = t.s.findTable(ButtonTable.key);
      if (btnTbl != null) {
        for (var r = 0; r < btnTbl.rowCount; r++) {
          final owner = btnTbl.owner(r);
          if (owner == null) continue;
          final idx = t.s.indexOf(owner);
          if (idx > 0 && t.s.children(idx).isEmpty) {
            y = t.rectOf(idx).top;
            break;
          }
        }
      }
      return (scrollId, y);
    });
    if (scroller != 0 && targetY > 200) {
      c.session.scrollBy(scroller, 0, targetY - 220);
      c.tick(0.0);
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
    }
    expect(c.lastError, isNull);

    // Verify ownsNativePointer parity across all 9 captured native controls in Kitchen Sink Forms.
    final nativePointerKeys = <Key64>{SliderTable.key, SegmentedControlTable.key, ColorPickerTable.key};
    final expectedKeys = <Key64>{
      ButtonTable.key, ToggleTable.key, ProgressTable.key, CheckboxTable.key, SliderTable.key,
      SelectTable.key, DatePickerTable.key, SegmentedControlTable.key, ColorPickerTable.key,
    };
    final seenKeys = <Key64>{};
    c.withTree((t) {
      final captured = captureTableOverlays(t, overlays, resources: c.resources);
      for (final entry in captured.entries) {
        final key = entry.overlay.tableKey;
        if (!expectedKeys.contains(key)) continue;
        seenKeys.add(key);
        final wantOwn = nativePointerKeys.contains(key) && entry.snapshot.visible && !entry.snapshot.disabled;
        expect(entry.overlay.ownsNativePointerErased(entry.snapshot), wantOwn,
            reason: '${entry.overlay.runtimeType}.ownsNativePointer parity (disabled=${entry.snapshot.disabled})');
        expect(captured.nativePointerNodeIds.contains(entry.snapshot.nodeId), wantOwn,
            reason: 'captured.nativePointerNodeIds must match ownsNativePointer for ${entry.overlay.runtimeType}');
      }
    });
    expect(seenKeys, expectedKeys, reason: 'all 9 native control overlays must be captured in Kitchen Sink Forms');

    final qaDir = Platform.environment['NV_QA_OUT_DIR'];
    if (qaDir != null && qaDir.isNotEmpty) {
      await tester.runAsync(() async {
        Directory(qaDir).createSync(recursive: true);
        final boundary = boundaryKey.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        final image = await boundary.toImage(pixelRatio: 1.0);
        final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
        File('$qaDir/kitchen-sink-forms-flutter.png').writeAsBytesSync(bytes!.buffer.asUint8List());
        image.dispose();
      });
    }
  });
}
