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

  testWidgets(
      'NvSelectFlutterOverlay handles empty options, OOB/disabled selection, pointerEventsNone, ancestor disabled, typography fontWeight/fontFamily, and missing Navigator/Localizations',
      (tester) async {
    final optBytes = encodeSelectOptions(const <NvSelectOption>[
      NvSelectOption(value: 'a', label: 'Alpha'),
      NvSelectOption(value: 'b', label: 'Beta', disabled: true),
      NvSelectOption(value: 'c', label: 'Gamma'),
    ])!;
    final emptyBytes = encodeSelectOptions(const <NvSelectOption>[])!;

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 320));
    final selEmpty = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
    final selOob = b.node(const Rect.fromLTWH(10, 56, 180, 36), parent: root);
    final selDisabledVal = b.node(const Rect.fromLTWH(10, 102, 180, 36), parent: root);
    final selPeNone = b.node(const Rect.fromLTWH(10, 148, 180, 36), parent: root);
    final disabledAncestor = b.node(const Rect.fromLTWH(10, 194, 180, 36), parent: root);
    final selChildOfDisabled = b.node(const Rect.fromLTWH(10, 194, 180, 36), parent: disabledAncestor);

    b
      ..pinSlot(_selectShape, 24)
      // Empty options
      ..bits(_selectShape, selEmpty, SelectTable.options, 11)
      ..bits(_selectShape, selEmpty, SelectTable.selectedIndex, 0)
      ..str(_selectShape, selEmpty, SelectTable.placeholder, 'No items')
      ..primarySlot(selEmpty, 24)
      // OOB selectedIndex + explicit typography weight & family
      ..bits(_selectShape, selOob, SelectTable.options, 10)
      ..bits(_selectShape, selOob, SelectTable.selectedIndex, 99)
      ..str(_selectShape, selOob, SelectTable.placeholder, 'Out of range')
      ..explicit(typographyShape, selOob, <FieldSpec>[
        TypographyTable.fontSize,
        TypographyTable.fontWeight,
        TypographyTable.fontFamily,
      ])
      ..f32(typographyShape, selOob, TypographyTable.fontSize, 18.0)
      ..bits(typographyShape, selOob, TypographyTable.fontWeight, 700)
      ..bits(typographyShape, selOob, TypographyTable.fontFamily, 12)
      ..primarySlot(selOob, 24)
      // Disabled option currently selected
      ..bits(_selectShape, selDisabledVal, SelectTable.options, 10)
      ..bits(_selectShape, selDisabledVal, SelectTable.selectedIndex, 1)
      ..primarySlot(selDisabledVal, 24)
      // pointerEventsNone
      ..bits(_selectShape, selPeNone, SelectTable.options, 10)
      ..bits(_selectShape, selPeNone, SelectTable.selectedIndex, 0)
      ..optBits(interactionShape, selPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(selPeNone, 24)
      // Ancestor Interaction.disabled
      ..bits(interactionShape, disabledAncestor, InteractionTable.disabled, 1)
      ..bits(_selectShape, selChildOfDisabled, SelectTable.options, 10)
      ..bits(_selectShape, selChildOfDisabled, SelectTable.selectedIndex, 0)
      ..primarySlot(selChildOfDisabled, 24);

    final controller = FakeNvCanvasController(b.build());
    controller.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    controller.payloads[11] = (SelectTable.optionsResourceKind, emptyBytes);
    controller.payloads[12] = (nvTextResKind, encodeTextRes('RobotoMono'));
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SizedBox(
            width: 260,
            height: 320,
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

    final dropdowns = tester.widgetList<DropdownButton<int>>(find.byType(DropdownButton<int>)).toList();
    expect(dropdowns.length, 5);
    // 0: empty options -> cannot open, value null
    expect(dropdowns[0].items, isEmpty);
    expect(dropdowns[0].value, isNull);
    expect(dropdowns[0].onChanged, isNull);
    // 1: OOB selectedIndex -> value null, fontWeight & fontFamily propagated to hint & items
    expect(dropdowns[1].value, isNull);
    expect(dropdowns[1].onChanged, isNotNull);
    final hintText = dropdowns[1].hint! as Text;
    expect(hintText.style?.fontWeight, FontWeight.w700);
    expect(hintText.style?.fontFamily, 'RobotoMono');
    expect(hintText.style?.fontSize, 18.0);
    final item0Text = dropdowns[1].items![0].child as Text;
    expect(item0Text.style?.fontWeight, FontWeight.w700);
    expect(item0Text.style?.fontFamily, 'RobotoMono');
    // 2: disabled option selected -> value == 1, item 1 disabled, still interactive
    expect(dropdowns[2].value, 1);
    expect(dropdowns[2].items![1].enabled, isFalse);
    expect(dropdowns[2].onChanged, isNotNull);
    // 3: pointerEventsNone -> onChanged null
    expect(dropdowns[3].onChanged, isNull);
    // 4: ancestor Interaction.disabled -> onChanged null
    expect(dropdowns[4].onChanged, isNull);

    // Bare tree without Navigator / MaterialLocalizations must render safely with onChanged == null.
    final bareBuilder = SceneBuilder();
    final bareRoot = bareBuilder.node(const Rect.fromLTWH(0, 0, 220, 60));
    final bareSel = bareBuilder.node(const Rect.fromLTWH(10, 10, 180, 36), parent: bareRoot);
    bareBuilder
      ..pinSlot(_selectShape, 24)
      ..bits(_selectShape, bareSel, SelectTable.options, 10)
      ..bits(_selectShape, bareSel, SelectTable.selectedIndex, 0)
      ..primarySlot(bareSel, 24);
    final bareController = FakeNvCanvasController(bareBuilder.build());
    bareController.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    addTearDown(bareController.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 220,
          height: 60,
          child: NvCanvasView(
            controller: bareController,
            tablePainters: <NvTablePainter>[NvSelectTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSelectFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Without MaterialLocalizations / Navigator, renders static trigger safely without crashing.
    expect(find.byType(DropdownButton<int>), findsNothing);
    expect(find.text('Alpha'), findsOneWidget);

    // With MaterialLocalizations but no Navigator, DropdownButton renders with onChanged == null.
    await tester.pumpWidget(
      Localizations(
        locale: const Locale('en', 'US'),
        delegates: const <LocalizationsDelegate<dynamic>>[
          DefaultMaterialLocalizations.delegate,
          DefaultWidgetsLocalizations.delegate,
        ],
        child: Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 220,
            height: 60,
            child: NvCanvasView(
              controller: bareController,
              tablePainters: <NvTablePainter>[NvSelectTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSelectFlutterOverlay()],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final bareDropdown = tester.widget<DropdownButton<int>>(find.byType(DropdownButton<int>));
    expect(bareDropdown.onChanged, isNull);
  });

  testWidgets('NvSelectFlutterOverlay syncs opaque/translucent dropdownColor, opens menu, and respects dark MaterialApp',
      (tester) async {
    final optBytes = encodeSelectOptions(const <NvSelectOption>[
      NvSelectOption(value: 'a', label: 'Alpha'),
      NvSelectOption(value: 'b', label: 'Beta'),
    ])!;
    final darkBg = packRgba(30, 41, 59);
    final translucentDarkBg = packRgba(30, 41, 59, 128);
    final lightFg = packRgba(241, 245, 249);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 140));
    final selOpaque = b.node(const Rect.fromLTWH(10, 10, 200, 40), parent: root);
    final selTranslucent = b.node(const Rect.fromLTWH(10, 60, 200, 40), parent: root);
    b
      ..pinSlot(_selectShape, 24)
      ..bits(_selectShape, selOpaque, SelectTable.options, 10)
      ..bits(_selectShape, selOpaque, SelectTable.selectedIndex, 0)
      ..bits(visualShape, selOpaque, VisualTable.background, darkBg)
      ..bits(typographyShape, selOpaque, TypographyTable.color, lightFg)
      ..explicit(typographyShape, selOpaque, <FieldSpec>[TypographyTable.color])
      ..primarySlot(selOpaque, 24)
      ..bits(_selectShape, selTranslucent, SelectTable.options, 10)
      ..bits(_selectShape, selTranslucent, SelectTable.selectedIndex, 0)
      ..bits(visualShape, selTranslucent, VisualTable.background, translucentDarkBg)
      ..bits(typographyShape, selTranslucent, TypographyTable.color, lightFg)
      ..explicit(typographyShape, selTranslucent, <FieldSpec>[TypographyTable.color])
      ..primarySlot(selTranslucent, 24);
    final controller = FakeNvCanvasController(b.build());
    controller.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData(brightness: Brightness.light),
        home: Scaffold(
          body: SizedBox(
            width: 240,
            height: 140,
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

    final dds = tester.widgetList<DropdownButton<int>>(find.byType(DropdownButton<int>)).toList();
    expect(dds.length, 2);
    expect(dds[0].dropdownColor, nvColor(darkBg));
    expect(dds[0].iconEnabledColor, nvColor(lightFg));
    expect(dds[0].iconDisabledColor, nvColor(lightFg));
    // Translucent Visual.background composites to an opaque dark popup background.
    expect(dds[1].dropdownColor, isNotNull);
    expect((dds[1].dropdownColor!.a * 255).round(), 255);

    // Actually tap to open the DropdownButton menu and select 'Beta'.
    await tester.tap(find.byType(DropdownButton<int>).first);
    await tester.pumpAndSettle();
    expect(find.text('Beta').last, findsOneWidget);
    await tester.tap(find.text('Beta').last);
    await tester.pumpAndSettle();
    expect(controller.dispatched.length, 1);

    // Unset Visual.background inside a dark MaterialApp must NOT force white dropdownColor,
    // and must use dark trigger surface + light text & chevron.
    final darkAppBuilder = SceneBuilder();
    final darkRoot = darkAppBuilder.node(const Rect.fromLTWH(0, 0, 240, 80));
    final darkSel = darkAppBuilder.node(const Rect.fromLTWH(10, 10, 200, 40), parent: darkRoot);
    darkAppBuilder
      ..pinSlot(_selectShape, 24)
      ..bits(_selectShape, darkSel, SelectTable.options, 10)
      ..bits(_selectShape, darkSel, SelectTable.selectedIndex, 0)
      ..primarySlot(darkSel, 24);
    final darkController = FakeNvCanvasController(darkAppBuilder.build());
    darkController.payloads[10] = (SelectTable.optionsResourceKind, optBytes);
    addTearDown(darkController.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData.dark(),
        home: Scaffold(
          body: SizedBox(
            width: 240,
            height: 80,
            child: NvCanvasView(
              controller: darkController,
              tablePainters: <NvTablePainter>[NvSelectTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSelectFlutterOverlay()],
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final darkDd = tester.widget<DropdownButton<int>>(find.byType(DropdownButton<int>));
    expect(darkDd.dropdownColor, isNull);
    expect(darkDd.iconEnabledColor, nvColor(nvSelectDarkTextRgba));
  });
}
