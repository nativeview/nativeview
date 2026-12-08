import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_color_picker_flutter/nativeview_color_picker_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _cpShape = TableShape(
  ColorPickerTable.key,
  ColorPickerTable.words,
  !ColorPickerTable.dense,
  ColorPickerTable.defaults,
);

Future<({ByteData raw, Uint8List png})> _renderImage(
  NvSceneTree tree,
  NvScenePainter painter,
  int w,
  int h,
) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()));
  painter.paint(canvas, tree, Offset.zero);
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
      'NvColorPickerFlutterOverlay opens AlertDialog, hides/shows Alpha slider, emits CHANGE & COMMIT, guards disabled/unmounted/no-Navigator, and defers visual children',
      (tester) async {
    SceneReader buildScene({
      required bool mainDisabled,
      required bool supportsAlpha,
      required bool includeMain,
      bool mainDarkRtl = false,
      double mainHeight = 36,
    }) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 260));
      b.pinSlot(_cpShape, 24);
      if (includeMain) {
        final cpMain = b.node(Rect.fromLTWH(10, 10, 140, mainHeight), parent: root);
        b
          ..bits(_cpShape, cpMain, ColorPickerTable.value, packColorRgba(0x25, 0x63, 0xEB, 0x80))
          ..bits(_cpShape, cpMain, ColorPickerTable.supportsAlpha, supportsAlpha ? 1 : 0)
          ..bits(_cpShape, cpMain, ColorPickerTable.disabled, mainDisabled ? 1 : 0)
          ..str(_cpShape, cpMain, ColorPickerTable.label, 'Fill color')
          ..primarySlot(cpMain, 24);
        if (mainDarkRtl) {
          b
            ..layoutDirection(cpMain, nvLayoutDirRtl)
            ..bits(visualShape, cpMain, VisualTable.colorScheme, NvColorSchemeHint.dark);
        }
      }
      final cpDisabled = b.node(const Rect.fromLTWH(10, 60, 140, 36), parent: root);
      final cpPeNone = b.node(const Rect.fromLTWH(10, 110, 140, 36), parent: root);
      final cpDeferred = b.node(const Rect.fromLTWH(10, 160, 140, 36), parent: root);
      final child = b.node(const Rect.fromLTWH(14, 164, 100, 24), parent: cpDeferred);
      b
        ..bits(_cpShape, cpDisabled, ColorPickerTable.value, packColorRgba(0xDC, 0x26, 0x26))
        ..bits(_cpShape, cpDisabled, ColorPickerTable.disabled, 1)
        ..primarySlot(cpDisabled, 24)
        ..bits(_cpShape, cpPeNone, ColorPickerTable.value, packColorRgba(0x16, 0xA3, 0x4A))
        ..optBits(interactionShape, cpPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
        ..primarySlot(cpPeNone, 24)
        ..bits(_cpShape, cpDeferred, ColorPickerTable.value, packColorRgba(0xFF, 0x00, 0xAA))
        ..str(textShape, child, TextTable.text, 'DeferredCP')
        ..primarySlot(cpDeferred, 24);
      return b.build();
    }

    // 1. supportsAlpha = false: hides Alpha slider (3 sliders), clamps alpha to 0xFF.
    final controller = FakeNvCanvasController(
      buildScene(mainDisabled: false, supportsAlpha: false, includeMain: true),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 300,
            height: 260,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvColorPickerTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
                NvColorPickerFlutterOverlay(),
              ],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Wide trigger shows #2563eb (opaque because supportsAlpha == false).
    expect(find.text('#2563eb'), findsOneWidget);
    expect(find.text('#dc2626'), findsOneWidget);

    // Tap main trigger -> opens AlertDialog with 3 sliders (R, G, B).
    await tester.tap(find.text('#2563eb'));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
    expect(find.byType(Slider), findsNWidgets(3));

    // Preset swatch exposes hex semantic label and deduplicates repeated taps.
    final redPreset = nvColorPickerPresetSwatches.first;
    expect(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.bySemanticsLabel(formatHexRgb(redPreset)),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(ValueKey<int>(redPreset)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<int>(redPreset)));
    await tester.pumpAndSettle();
    expect(controller.dispatched.length, 1);
    expect(controller.dispatched.last.event, ColorPickerTable.eventChange);
    expect(decodeColorPayload(controller.dispatched.last.rawPayload![0]), redPreset);

    // Tap OK -> emits COMMIT with opaque red.
    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();
    expect(controller.dispatched.length, 2);
    expect(controller.dispatched.last.event, ColorPickerTable.eventCommit);
    expect(decodeColorPayload(controller.dispatched.last.rawPayload![0]), redPreset);

    // 2. supportsAlpha = true + dark + RTL + short height (< 28px must not overflow).
    controller.dispatched.clear();
    controller.publish(
      buildScene(mainDisabled: false, supportsAlpha: true, includeMain: true, mainDarkRtl: true, mainHeight: 20),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('#2563eb80'), findsOneWidget);
    await tester.tap(find.text('#2563eb80'));
    await tester.pumpAndSettle();
    expect(find.byType(Slider), findsNWidgets(4));
    final dlgWidget = tester.widget<AlertDialog>(find.byType(AlertDialog));
    expect(dlgWidget.backgroundColor, nvColor(nvColorPickerSurfaceRgba(dark: true)));
    expect(Directionality.of(tester.element(find.byType(AlertDialog))), TextDirection.rtl);

    // Cancel closes dialog without dispatching COMMIT.
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(controller.dispatched.where((e) => e.event == ColorPickerTable.eventCommit), isEmpty);

    // Reopen and verify disabling node dismisses the open dialog route.
    await tester.tap(find.text('#2563eb80'));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
    await tester.tap(find.byKey(ValueKey<int>(redPreset)));
    await tester.pumpAndSettle();
    final expectedAlphaRed = packColorRgba(colorRed(redPreset), colorGreen(redPreset), colorBlue(redPreset), 0x80);
    expect(decodeColorPayload(controller.dispatched.last.rawPayload![0]), expectedAlphaRed);

    controller.dispatched.clear();
    controller.publish(buildScene(mainDisabled: true, supportsAlpha: true, includeMain: true));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(controller.dispatched.where((e) => e.table == ColorPickerTable.key), isEmpty);

    // Re-enable, reopen, then unmount main node (includeMain: false) -> dialog route dismissed cleanly.
    controller.publish(buildScene(mainDisabled: false, supportsAlpha: false, includeMain: true));
    await tester.pumpAndSettle();
    await tester.tap(find.text('#2563eb'));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);
    controller.publish(buildScene(mainDisabled: false, supportsAlpha: false, includeMain: false));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);

    // Bare tree without Navigator / MaterialLocalizations renders without crashing.
    final bareController = FakeNvCanvasController(
      buildScene(mainDisabled: false, supportsAlpha: false, includeMain: true),
    );
    addTearDown(bareController.dispose);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 260,
          child: NvCanvasView(
            controller: bareController,
            tablePainters: <NvTablePainter>[NvColorPickerTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
              NvColorPickerFlutterOverlay(),
            ],
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.tap(find.text('#2563eb'), warnIfMissed: false);
    await tester.pump();
    expect(bareController.dispatched, isEmpty);
  });

  test('NvColorPickerTablePainter renders opaque swatch, alpha checkerboard, wide hex, dark scheme, and saveLayer disabled',
      () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 200));
    final cpCompact = b.node(const Rect.fromLTWH(16, 12, 44, 32), parent: root);
    final cpAlphaWide = b.node(const Rect.fromLTWH(76, 12, 160, 32), parent: root);
    final cpDarkWide = b.node(const Rect.fromLTWH(16, 60, 160, 32), parent: root);
    final cpSharp = b.node(const Rect.fromLTWH(16, 108, 44, 32), parent: root);

    b
      ..pinSlot(_cpShape, 24)
      ..bits(visualShape, root, VisualTable.background, packRgba(248, 250, 252))
      ..bits(_cpShape, cpCompact, ColorPickerTable.value, packColorRgba(37, 99, 235))
      ..primarySlot(cpCompact, 24)
      ..bits(_cpShape, cpAlphaWide, ColorPickerTable.value, packColorRgba(16, 185, 129, 0x80))
      ..bits(_cpShape, cpAlphaWide, ColorPickerTable.supportsAlpha, 1)
      ..primarySlot(cpAlphaWide, 24)
      ..bits(_cpShape, cpDarkWide, ColorPickerTable.value, packColorRgba(236, 72, 153))
      ..bits(visualShape, cpDarkWide, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(cpDarkWide, 24)
      ..bits(_cpShape, cpSharp, ColorPickerTable.value, packColorRgba(220, 38, 38))
      ..f32(visualShape, cpSharp, VisualTable.borderRadius, 0.0)
      ..primarySlot(cpSharp, 24);

    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvColorPickerTablePainter()]);
    final out = await _renderImage(b.tree(), painter, 260, 200);
    painter.dispose();

    final pxBytes = out.raw.buffer.asUint8List();
    // Compact blue swatch interior.
    final bluePx = pixelAt(pxBytes, 260, 38, 28);
    expect(bluePx.$1, closeTo(37, 8));
    expect(bluePx.$2, closeTo(99, 8));
    expect(bluePx.$3, closeTo(235, 8));
    // Sharp corner pixel at (16, 108) is opaque when explicitZeroRadius = 0.
    expect(pixelAt(pxBytes, 260, 16, 108).$4, 255);

    // Transparent-root disabled saveLayer check (~50% alpha).
    final db = SceneBuilder();
    final dRoot = db.node(const Rect.fromLTWH(0, 0, 80, 60));
    final dCp = db.node(const Rect.fromLTWH(10, 10, 44, 32), parent: dRoot);
    db
      ..pinSlot(_cpShape, 24)
      ..bits(_cpShape, dCp, ColorPickerTable.value, packColorRgba(37, 99, 235))
      ..bits(_cpShape, dCp, ColorPickerTable.disabled, 1)
      ..primarySlot(dCp, 24);
    final dp = NvScenePainter(tablePainters: <NvTablePainter>[NvColorPickerTablePainter()]);
    final dOut = await _renderImage(db.tree(), dp, 80, 60);
    dp.dispose();
    expect(pixelAt(dOut.raw.buffer.asUint8List(), 80, 32, 26).$4, inInclusiveRange(110, 145));

    final qaDir = Platform.environment['NV_QA_PNG_DIR'];
    if (qaDir != null && qaDir.isNotEmpty) {
      Directory(qaDir).createSync(recursive: true);
      File('$qaDir/color_picker_painter.png').writeAsBytesSync(out.png);
    }
  });
}
