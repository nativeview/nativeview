import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_slider_flutter/nativeview_slider_flutter.dart';

final _sliderShape = TableShape(
  SliderTable.key,
  SliderTable.words,
  !SliderTable.dense,
  SliderTable.defaults,
);

final class _FakeCanvasController extends ChangeNotifier implements NvCanvasController {
  _FakeCanvasController(this._scene);

  final SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final List<RuntimeEvent> rawPointerEvents = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override
  void dispatch(List<RuntimeEvent> events) => dispatched.addAll(events);
  @override
  int dispatchPointer(RuntimeEvent event) {
    rawPointerEvents.add(event);
    return 0;
  }

  @override
  void reportFocus(int nodeId, {required bool focused}) {}
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool forwardKey(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      false;
  @override
  void dispose() {
    _disposed = true;
    _close.dispose();
    _focused.dispose();
    super.dispose();
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Future<ByteData> _renderRgba(NvSceneTree tree, NvScenePainter painter, int w, int h,
    {Set<int>? suppressedNodes, Set<int>? chromeOwnedNodes}) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()));
  painter.paint(canvas, tree, Offset.zero,
      suppressedNodes: suppressedNodes, chromeOwnedNodes: chromeOwnedNodes);
  final pic = rec.endRecording();
  final img = await pic.toImage(w, h);
  final bytes = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  img.dispose();
  pic.dispose();
  return bytes;
}

int _countOpaque(ByteData bytes) {
  var count = 0;
  for (var i = 3; i < bytes.lengthInBytes; i += 4) {
    if (bytes.getUint8(i) > 0) count++;
  }
  return count;
}

void main() {
  testWidgets(
      'NvSliderFlutterOverlay mounts Slider.adaptive, dispatches Change+Commit with f32 bits, supports vertical & Semantics, and absorbs disabled hits',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 280));
    final slMain = b.node(const Rect.fromLTWH(10, 10, 180, 44), parent: root);
    final slDisabled = b.node(const Rect.fromLTWH(10, 64, 180, 44), parent: root);
    final disabledGroup = b.node(const Rect.fromLTWH(10, 118, 200, 52), parent: root);
    final slInherited = b.node(const Rect.fromLTWH(10, 122, 180, 44), parent: disabledGroup);
    final slVertical = b.node(const Rect.fromLTWH(210, 10, 40, 180), parent: root);

    final green = packRgba(16, 185, 129);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, slMain, SliderTable.value, 20)
      ..f32(_sliderShape, slMain, SliderTable.min, 0)
      ..f32(_sliderShape, slMain, SliderTable.max, 100)
      ..f32(_sliderShape, slMain, SliderTable.step, 10)
      ..str(_sliderShape, slMain, SliderTable.label, 'Fallback')
      ..optBits(_sliderShape, slMain, SliderTable.tint, green)
      ..str(a11yShape, slMain, AccessibilityTable.label, 'Master Volume')
      ..primarySlot(slMain, 24)
      ..f32(_sliderShape, slDisabled, SliderTable.value, 50)
      ..f32(_sliderShape, slDisabled, SliderTable.max, 100)
      ..bits(_sliderShape, slDisabled, SliderTable.disabled, 1)
      ..primarySlot(slDisabled, 24)
      ..bits(interactionShape, disabledGroup, InteractionTable.disabled, 1)
      ..f32(_sliderShape, slInherited, SliderTable.value, 30)
      ..f32(_sliderShape, slInherited, SliderTable.max, 100)
      ..primarySlot(slInherited, 24)
      ..f32(_sliderShape, slVertical, SliderTable.value, 60)
      ..f32(_sliderShape, slVertical, SliderTable.max, 100)
      ..bits(_sliderShape, slVertical, SliderTable.vertical, 1)
      ..primarySlot(slVertical, 24);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 260,
            height: 280,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvSliderTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      final sliders = tester.widgetList<Slider>(find.byType(Slider)).toList();
      expect(sliders.length, 4);
      expect(sliders[0].value, 20.0);
      expect(sliders[0].divisions, 10);
      expect(sliders[0].activeColor, nvColor(green));
      expect(sliders[1].onChanged, isNull);
      expect(sliders[2].onChanged, isNull);
      expect(find.byType(RotatedBox), findsOneWidget);
      expect(tester.widget<RotatedBox>(find.byType(RotatedBox)).quarterTurns, 3);

      final semFinder = find.bySemanticsLabel('Master Volume');
      expect(semFinder, findsOneWidget);
      final semData = tester.getSemantics(semFinder).getSemanticsData();
      expect(semData.value, '20');
      expect(semData.hasAction(SemanticsAction.increase), isTrue);

      // Drag enabled slider -> Change + Commit with valid f32 payload[0].
      await tester.drag(find.byType(Slider).first, const Offset(80, 0));
      await tester.pump();

      final sliderEvents = controller.dispatched.where((e) => e.table == SliderTable.key).toList();
      expect(sliderEvents.any((e) => e.event == SliderTable.eventChange), isTrue);
      expect(sliderEvents.any((e) => e.event == SliderTable.eventCommit), isTrue);
      final commitEv = sliderEvents.lastWhere((e) => e.event == SliderTable.eventCommit);
      final decodedVal = decodeSliderValueBits(commitEv.rawPayload![0]);
      expect(decodedVal, isNotNull);
      expect(decodedVal!, greaterThan(20.0));
      expect(decodedVal % 10.0, closeTo(0.0, 0.001));

      // Disabled and ancestor-disabled absorb hits without canvas fallthrough.
      controller.dispatched.clear();
      await tester.tapAt(const Offset(100, 86));
      await tester.tapAt(const Offset(100, 144));
      await tester.pump();
      expect(controller.dispatched, isEmpty);
      expect(controller.rawPointerEvents, isEmpty);
    } finally {
      semHandle.dispose();
    }
  });

  testWidgets('NvSliderFlutterOverlay respects pointerEvents=none and visual-children deferral',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 220, 180));
    final peNone = b.node(const Rect.fromLTWH(10, 10, 180, 40), parent: root);
    final withInline = b.node(const Rect.fromLTWH(10, 60, 180, 40), parent: root);
    b.node(const Rect.fromLTWH(14, 64, 16, 16), parent: withInline, inline: true);
    final composite = b.node(const Rect.fromLTWH(10, 110, 180, 40), parent: root);
    final child = b.node(const Rect.fromLTWH(16, 116, 40, 24), parent: composite);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, peNone, SliderTable.value, 50)
      ..f32(_sliderShape, peNone, SliderTable.max, 100)
      ..optBits(interactionShape, peNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(peNone, 24)
      ..f32(_sliderShape, withInline, SliderTable.value, 25)
      ..f32(_sliderShape, withInline, SliderTable.max, 100)
      ..primarySlot(withInline, 24)
      ..f32(_sliderShape, composite, SliderTable.value, 75)
      ..f32(_sliderShape, composite, SliderTable.max, 100)
      ..primarySlot(composite, 24)
      ..str(textShape, child, TextTable.text, 'CustomSlider');

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 220,
          height: 180,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(Slider), findsNWidgets(2));
    await tester.tapAt(const Offset(100, 30));
    await tester.pump();
    expect(controller.dispatched.where((e) => e.nodeId == peNone), isEmpty);
    expect(controller.rawPointerEvents, isNotEmpty);
  });

  test('NvSliderTablePainter ownsBoxChrome, honors Visual.background, and applies Visual.opacity once',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSliderTablePainter()]);
    addTearDown(painter.dispose);

    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 160, 28));
    final s1 = b1.node(const Rect.fromLTWH(0, 0, 160, 28), parent: r1);
    b1
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, s1, SliderTable.value, 50)
      ..f32(_sliderShape, s1, SliderTable.max, 100)
      ..bits(_sliderShape, s1, SliderTable.disabled, 1)
      ..optBits(_sliderShape, s1, SliderTable.tint, packRgba(37, 99, 235))
      ..f32(visualShape, s1, VisualTable.opacity, 0.5)
      ..primarySlot(s1, 24);
    final rgba1 = await _renderRgba(b1.tree(), painter, 160, 28);
    // Active rail left of center at (20, 14): explicit opacity=0.5 applied once -> ~128 alpha.
    final alpha = rgba1.getUint8(((14 * 160) + 20) * 4 + 3);
    expect(alpha, inInclusiveRange(120, 136));

    // ownsBoxChrome skips canvas painting beneath overlay.
    final rgbaSuppressed = await _renderRgba(
      b1.tree(),
      painter,
      160,
      28,
      suppressedNodes: <int>{s1},
      chromeOwnedNodes: <int>{s1},
    );
    expect(_countOpaque(rgbaSuppressed), 0);

    // Inactive rail right of thumb honors Visual.background.
    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 160, 28));
    final s2 = b2.node(const Rect.fromLTWH(0, 0, 160, 28), parent: r2);
    b2
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, s2, SliderTable.value, 20)
      ..f32(_sliderShape, s2, SliderTable.max, 100)
      ..bits(visualShape, s2, VisualTable.background, packRgba(210, 140, 60))
      ..primarySlot(s2, 24);
    final rgba2 = await _renderRgba(b2.tree(), painter, 160, 28);
    final off = ((14 * 160) + 130) * 4;
    expect(
      (rgba2.getUint8(off), rgba2.getUint8(off + 1), rgba2.getUint8(off + 2), rgba2.getUint8(off + 3)),
      (210, 140, 60, 255),
    );

    // Rail bounds stay inside [thumbR, width - thumbR]: no protruding stubs at x=1 or x=158.
    expect(rgba2.getUint8(((14 * 160) + 1) * 4 + 3), 0);
    expect(rgba2.getUint8(((14 * 160) + 158) * 4 + 3), 0);
  });

  testWidgets(
      'NvSliderFlutterOverlay vertical drag works under RTL host, handles degenerate ranges, preserves SliderTheme disabled colors, and mounts cleanly with or without ancestor Overlay',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 240));
    final slVert = b.node(const Rect.fromLTWH(10, 10, 44, 180), parent: root);
    final slPeNone = b.node(const Rect.fromLTWH(70, 10, 170, 44), parent: root);
    final slDegenEq = b.node(const Rect.fromLTWH(70, 64, 170, 44), parent: root);
    final slDegenNan = b.node(const Rect.fromLTWH(70, 118, 170, 44), parent: root);
    final slRtl = b.node(const Rect.fromLTWH(70, 172, 170, 44), parent: root);

    final activeTint = packRgba(37, 99, 235);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, slVert, SliderTable.value, 20)
      ..f32(_sliderShape, slVert, SliderTable.min, 0)
      ..f32(_sliderShape, slVert, SliderTable.max, 100)
      ..bits(_sliderShape, slVert, SliderTable.vertical, 1)
      ..layoutDirection(slVert, nvLayoutDirRtl)
      ..primarySlot(slVert, 24)
      ..f32(_sliderShape, slPeNone, SliderTable.value, 50)
      ..f32(_sliderShape, slPeNone, SliderTable.max, 100)
      ..optBits(_sliderShape, slPeNone, SliderTable.tint, activeTint)
      ..optBits(interactionShape, slPeNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(slPeNone, 24)
      ..f32(_sliderShape, slDegenEq, SliderTable.value, 5)
      ..f32(_sliderShape, slDegenEq, SliderTable.min, 5)
      ..f32(_sliderShape, slDegenEq, SliderTable.max, 5)
      ..primarySlot(slDegenEq, 24)
      ..f32(_sliderShape, slDegenNan, SliderTable.value, double.nan)
      ..f32(_sliderShape, slDegenNan, SliderTable.min, double.nan)
      ..f32(_sliderShape, slDegenNan, SliderTable.max, double.nan)
      ..primarySlot(slDegenNan, 24)
      ..f32(_sliderShape, slRtl, SliderTable.value, 20)
      ..f32(_sliderShape, slRtl, SliderTable.min, 0)
      ..f32(_sliderShape, slRtl, SliderTable.max, 100)
      ..layoutDirection(slRtl, nvLayoutDirRtl)
      ..primarySlot(slRtl, 24);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    // Mount WITHOUT ancestor Overlay under RTL Directionality, then re-mount WITH MaterialApp (ancestor Overlay).
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.rtl,
        child: SizedBox(
          width: 260,
          height: 240,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    final sliders = tester.widgetList<Slider>(find.byType(Slider)).toList();
    expect(sliders.length, 5);
    expect(sliders[1].onChanged, isNull, reason: 'pointerEvents=none disables Slider callback');
    expect(sliders[2].onChanged, isNull, reason: 'min==max disables Slider callback');
    expect(sliders[3].onChanged, isNull, reason: 'NaN bounds disables Slider callback');

    // pointerEvents=none slider retains active color via Theme sliderTheme disabled* overrides.
    final peNoneTheme = SliderTheme.of(tester.element(find.byType(Slider).at(1)));
    expect(peNoneTheme.disabledActiveTrackColor, nvColor(activeTint));
    expect(peNoneTheme.disabledThumbColor, nvColor(activeTint));

    // Vertical slider dragged upward under RTL host still increases value.
    await tester.dragFrom(const Offset(32, 165), const Offset(0, -135));
    await tester.pump();
    final vertCommits = controller.dispatched
        .where((e) => e.nodeId == slVert && e.table == SliderTable.key && e.event == SliderTable.eventCommit)
        .toList();
    expect(vertCommits, isNotEmpty);
    final vertVal = decodeSliderValueBits(vertCommits.last.rawPayload![0]);
    expect(vertVal, isNotNull);
    expect(vertVal!, greaterThan(60.0));

    // RTL horizontal slider dragged left increases value.
    controller.dispatched.clear();
    await tester.dragFrom(const Offset(210, 194), const Offset(-110, 0));
    await tester.pump();
    final rtlCommits = controller.dispatched
        .where((e) => e.nodeId == slRtl && e.table == SliderTable.key && e.event == SliderTable.eventCommit)
        .toList();
    expect(rtlCommits, isNotEmpty);
    final rtlVal = decodeSliderValueBits(rtlCommits.last.rawPayload![0]);
    expect(rtlVal, isNotNull);
    expect(rtlVal!, greaterThan(40.0));

    // Re-mount inside MaterialApp (ancestor Overlay present) and dispose cleanly with zero Overlay asserts.
    await tester.pumpWidget(
      MaterialApp(
        home: SizedBox(
          width: 260,
          height: 240,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();
    expect(find.byType(Slider), findsNWidgets(5));
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  test('NvSliderTablePainter mirrors RTL fill and uses single saveLayer for implicit disabled dimming',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSliderTablePainter()]);
    addTearDown(painter.dispose);

    // RTL horizontal slider at value=25: active fill is on the RIGHT side of the thumb, inactive on LEFT.
    final activeColor = packRgba(37, 99, 235);
    final trackColor = packRgba(210, 140, 60);
    final bRtl = SceneBuilder();
    final rRtl = bRtl.node(const Rect.fromLTWH(0, 0, 160, 28));
    final sRtl = bRtl.node(const Rect.fromLTWH(0, 0, 160, 28), parent: rRtl);
    bRtl
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, sRtl, SliderTable.value, 25)
      ..f32(_sliderShape, sRtl, SliderTable.max, 100)
      ..optBits(_sliderShape, sRtl, SliderTable.tint, activeColor)
      ..bits(visualShape, sRtl, VisualTable.background, trackColor)
      ..layoutDirection(sRtl, nvLayoutDirRtl)
      ..primarySlot(sRtl, 24);
    final rgbaRtl = await _renderRgba(bRtl.tree(), painter, 160, 28);
    final leftOff = ((14 * 160) + 30) * 4;
    final rightOff = ((14 * 160) + 140) * 4;
    expect(
      (rgbaRtl.getUint8(leftOff), rgbaRtl.getUint8(leftOff + 1), rgbaRtl.getUint8(leftOff + 2)),
      (210, 140, 60),
      reason: 'RTL inactive track on left',
    );
    expect(
      (rgbaRtl.getUint8(rightOff), rgbaRtl.getUint8(rightOff + 1), rgbaRtl.getUint8(rightOff + 2)),
      (37, 99, 235),
      reason: 'RTL active fill on right',
    );

    // Implicit disabled dimming (no Visual.opacity): thumb center overlaps rail, single saveLayer keeps alpha ~128.
    final bDis = SceneBuilder();
    final rDis = bDis.node(const Rect.fromLTWH(0, 0, 160, 28));
    final sDis = bDis.node(const Rect.fromLTWH(0, 0, 160, 28), parent: rDis);
    bDis
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, sDis, SliderTable.value, 50)
      ..f32(_sliderShape, sDis, SliderTable.max, 100)
      ..bits(_sliderShape, sDis, SliderTable.disabled, 1)
      ..optBits(_sliderShape, sDis, SliderTable.tint, activeColor)
      ..primarySlot(sDis, 24);
    final rgbaDis = await _renderRgba(bDis.tree(), painter, 160, 28);
    // Center of thumb at (80, 14) overlaps rail; without saveLayer alpha would compound to ~191.
    final thumbAlpha = rgbaDis.getUint8(((14 * 160) + 80) * 4 + 3);
    expect(thumbAlpha, inInclusiveRange(120, 136));
  });

  test('NvSliderTablePainter renders thumbless fluid capsule with bidirectional neutral fill and ticks',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSliderTablePainter()]);
    addTearDown(painter.dispose);

    final activeColor = packRgba(37, 99, 235);
    final trackColor = packRgba(210, 140, 60);
    final b = SceneBuilder();
    final r = b.node(const Rect.fromLTWH(0, 0, 160, 28));
    final sl = b.node(const Rect.fromLTWH(0, 0, 160, 28), parent: r);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, sl, SliderTable.value, 75)
      ..f32(_sliderShape, sl, SliderTable.min, 0)
      ..f32(_sliderShape, sl, SliderTable.max, 100)
      ..bits(_sliderShape, sl, SliderTable.style, NvSliderStyle.fluid)
      ..optBits(_sliderShape, sl, SliderTable.neutralValue, f32ToBits(50.0))
      ..bits(_sliderShape, sl, SliderTable.tickCount, 5)
      ..optBits(_sliderShape, sl, SliderTable.tint, activeColor)
      ..bits(visualShape, sl, VisualTable.background, trackColor)
      ..primarySlot(sl, 24);

    final rgba = await _renderRgba(b.tree(), painter, 160, 28);
    // At x=30 (below neutral 50%): inactive track color.
    final leftOff = ((14 * 160) + 30) * 4;
    expect(
      (rgba.getUint8(leftOff), rgba.getUint8(leftOff + 1), rgba.getUint8(leftOff + 2)),
      (210, 140, 60),
      reason: 'below neutral anchor stays inactive track color',
    );
    // At x=100 (between neutral 50% and value 75%): active fill color.
    final midOff = ((14 * 160) + 100) * 4;
    expect(
      (rgba.getUint8(midOff), rgba.getUint8(midOff + 1), rgba.getUint8(midOff + 2)),
      (37, 99, 235),
      reason: 'between neutral and value is active fill color',
    );
    // At x=145 (above value 75%): inactive track color.
    final rightOff = ((14 * 160) + 145) * 4;
    expect(
      (rgba.getUint8(rightOff), rgba.getUint8(rightOff + 1), rgba.getUint8(rightOff + 2)),
      (210, 140, 60),
      reason: 'above value stays inactive track color',
    );
    // Thumbless: top of box at y=2 above the 7px resting capsule is transparent (no 20px thumb).
    expect(rgba.getUint8(((2 * 160) + 120) * 4 + 3), 0);
  });

  testWidgets(
      'NvSliderFlutterOverlay fluid slider dispatches Stretch + tick-snapped Change/Commit across LTR, RTL, vertical, and Semantics',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 260, 220));
    final slHoriz = b.node(const Rect.fromLTWH(20, 10, 160, 36), parent: root);
    final slVert = b.node(const Rect.fromLTWH(200, 10, 40, 160), parent: root);
    final slRtl = b.node(const Rect.fromLTWH(20, 64, 160, 36), parent: root);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, slHoriz, SliderTable.value, 50)
      ..f32(_sliderShape, slHoriz, SliderTable.min, 0)
      ..f32(_sliderShape, slHoriz, SliderTable.max, 100)
      ..bits(_sliderShape, slHoriz, SliderTable.style, NvSliderStyle.fluid)
      ..optBits(_sliderShape, slHoriz, SliderTable.neutralValue, f32ToBits(50.0))
      ..bits(_sliderShape, slHoriz, SliderTable.tickCount, 5)
      ..bits(_sliderShape, slHoriz, SliderTable.snapToTicks, 1)
      ..str(_sliderShape, slHoriz, SliderTable.label, 'Fluid Balance')
      ..primarySlot(slHoriz, 24)
      ..f32(_sliderShape, slVert, SliderTable.value, 25)
      ..f32(_sliderShape, slVert, SliderTable.min, 0)
      ..f32(_sliderShape, slVert, SliderTable.max, 100)
      ..bits(_sliderShape, slVert, SliderTable.vertical, 1)
      ..bits(_sliderShape, slVert, SliderTable.style, NvSliderStyle.fluid)
      ..primarySlot(slVert, 24)
      ..f32(_sliderShape, slRtl, SliderTable.value, 20)
      ..f32(_sliderShape, slRtl, SliderTable.min, 0)
      ..f32(_sliderShape, slRtl, SliderTable.max, 100)
      ..bits(_sliderShape, slRtl, SliderTable.style, NvSliderStyle.fluid)
      ..layoutDirection(slRtl, nvLayoutDirRtl)
      ..primarySlot(slRtl, 24);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 260,
            height: 220,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvSliderTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      // Fluid sliders render thumbless CustomPaint instead of Material Slider.
      expect(find.byType(Slider), findsNothing);

      final semFinder = find.bySemanticsLabel('Fluid Balance');
      expect(semFinder, findsOneWidget);
      final semData = tester.getSemantics(semFinder).getSemanticsData();
      expect(semData.value, '50');
      expect(semData.increasedValue, '75');
      expect(semData.decreasedValue, '25');

      // Drag horizontal fluid slider past right edge -> positive STRETCH then 0.0 on release + COMMIT 100.
      final gesture = await tester.startGesture(const Offset(100, 28));
      await gesture.moveTo(const Offset(215, 28));
      await tester.pump(const Duration(milliseconds: 50));
      await gesture.up();
      await tester.pumpAndSettle();

      final horizStretch = controller.dispatched
          .where((e) => e.nodeId == slHoriz && e.table == SliderTable.key && e.event == SliderTable.eventStretch)
          .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
          .toList();
      expect(horizStretch.length, greaterThanOrEqualTo(2));
      expect(horizStretch.first, greaterThan(0.0));
      expect(horizStretch.last, closeTo(0.0, 1e-4));

      final horizCommit = controller.dispatched
          .lastWhere((e) => e.nodeId == slHoriz && e.table == SliderTable.key && e.event == SliderTable.eventCommit);
      expect(decodeSliderValueBits(horizCommit.rawPayload![0]), closeTo(100.0, 1e-4));

      // Drag past left edge and cancel -> negative STRETCH then 0.0 on cancel, no COMMIT.
      controller.dispatched.clear();
      final cancelGesture = await tester.startGesture(const Offset(40, 28));
      await cancelGesture.moveTo(const Offset(-15, 28));
      await tester.pump(const Duration(milliseconds: 50));
      await cancelGesture.cancel();
      await tester.pumpAndSettle();

      final cancelStretch = controller.dispatched
          .where((e) => e.nodeId == slHoriz && e.table == SliderTable.key && e.event == SliderTable.eventStretch)
          .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
          .toList();
      expect(cancelStretch.any((v) => v < 0.0), isTrue);
      expect(cancelStretch.last, closeTo(0.0, 1e-4));
      expect(
        controller.dispatched.any((e) => e.nodeId == slHoriz && e.event == SliderTable.eventCommit),
        isFalse,
      );

      // Vertical fluid slider overscroll past top -> positive STRETCH.
      controller.dispatched.clear();
      final vertGesture = await tester.startGesture(const Offset(220, 90));
      await vertGesture.moveTo(const Offset(220, -20));
      await vertGesture.up();
      await tester.pumpAndSettle();
      final vertStretch = controller.dispatched
          .where((e) => e.nodeId == slVert && e.table == SliderTable.key && e.event == SliderTable.eventStretch)
          .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
          .toList();
      expect(vertStretch.any((v) => v > 0.0), isTrue);
      expect(vertStretch.last, closeTo(0.0, 1e-4));

      // RTL fluid slider overscroll past left -> positive STRETCH toward max.
      controller.dispatched.clear();
      final rtlGesture = await tester.startGesture(const Offset(100, 82));
      await rtlGesture.moveTo(const Offset(-20, 82));
      await rtlGesture.up();
      await tester.pumpAndSettle();
      final rtlStretch = controller.dispatched
          .where((e) => e.nodeId == slRtl && e.table == SliderTable.key && e.event == SliderTable.eventStretch)
          .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
          .toList();
      expect(rtlStretch.any((v) => v > 0.0), isTrue);
      expect(rtlStretch.last, closeTo(0.0, 1e-4));
    } finally {
      semHandle.dispose();
    }
  });
}
