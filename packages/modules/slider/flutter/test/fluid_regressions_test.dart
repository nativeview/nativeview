import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_slider_flutter/nativeview_slider_flutter.dart';
import 'package:nativeview_slider_flutter/src/fluid_widget.dart';

final _sliderShape = TableShape(
  SliderTable.key,
  SliderTable.words,
  !SliderTable.dense,
  SliderTable.defaults,
);

final class _MutableController extends ChangeNotifier implements NvCanvasController {
  _MutableController(this._scene);

  SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void updateScene(SceneReader next) {
    _scene = next;
    notifyListeners();
  }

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
  int dispatchPointer(RuntimeEvent event) => 0;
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
  test('paintFluidSliderCapsule handles tiny < 1px and < 3.33px boxes and tickCount = 65535 without throwing',
      () {
    final fill = Paint()
      ..style = PaintingStyle.fill
      ..isAntiAlias = true;
    for (final rect in const <Rect>[
      Rect.fromLTWH(0, 0, 0.4, 0.4),
      Rect.fromLTWH(0, 0, 100, 0.5),
      Rect.fromLTWH(0, 0, 100, 2.0),
      Rect.fromLTWH(0, 0, 2.0, 100),
      Rect.fromLTWH(0, 0, 160, 28),
    ]) {
      final rec = ui.PictureRecorder();
      final canvas = Canvas(rec, const Rect.fromLTWH(0, 0, 200, 200));
      paintFluidSliderCapsule(
        canvas: canvas,
        rect: rect,
        valueFraction: 0.5,
        neutralFraction: 0.25,
        tickCount: 65535,
        vertical: rect.height > rect.width,
        isRtl: false,
        activeT: 0.0,
        stretchPx: 0.0,
        activeColor: const Color(0xFF2563EB),
        trackColor: const Color(0xFFE2E8F0),
        fillPaint: fill,
      );
      rec.endRecording().dispose();
    }
  });

  test('NvSliderTablePainter default style honors neutralValue and capped tickCount', () async {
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
      ..optBits(_sliderShape, sl, SliderTable.neutralValue, f32ToBits(50.0))
      ..bits(_sliderShape, sl, SliderTable.tickCount, 5)
      ..optBits(_sliderShape, sl, SliderTable.tint, activeColor)
      ..bits(visualShape, sl, VisualTable.background, trackColor)
      ..primarySlot(sl, 24);

    final rgba = await _renderRgba(b.tree(), painter, 160, 28);
    // Below neutral (x=30) stays inactive track color; between neutral 50% and value 75% (x=100) is active.
    final leftOff = ((14 * 160) + 30) * 4;
    expect(
      (rgba.getUint8(leftOff), rgba.getUint8(leftOff + 1), rgba.getUint8(leftOff + 2)),
      (210, 140, 60),
    );
    final midOff = ((14 * 160) + 100) * 4;
    expect(
      (rgba.getUint8(midOff), rgba.getUint8(midOff + 1), rgba.getUint8(midOff + 2)),
      (37, 99, 235),
    );

    // Also verify default painter handles tickCount = 65535 without throwing or stalling.
    final bMax = SceneBuilder();
    final rMax = bMax.node(const Rect.fromLTWH(0, 0, 160, 28));
    final slMax = bMax.node(const Rect.fromLTWH(0, 0, 160, 28), parent: rMax);
    bMax
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, slMax, SliderTable.value, 50)
      ..f32(_sliderShape, slMax, SliderTable.max, 100)
      ..bits(_sliderShape, slMax, SliderTable.tickCount, 65535)
      ..primarySlot(slMax, 24);
    await _renderRgba(bMax.tree(), painter, 160, 28);
  });

  testWidgets('NvSliderFlutterOverlay caps default Slider divisions on tickCount = 65535', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 60));
    final sl = b.node(const Rect.fromLTWH(10, 10, 180, 40), parent: root);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, sl, SliderTable.value, 50)
      ..f32(_sliderShape, sl, SliderTable.min, 0)
      ..f32(_sliderShape, sl, SliderTable.max, 100)
      ..bits(_sliderShape, sl, SliderTable.tickCount, 65535)
      ..bits(_sliderShape, sl, SliderTable.snapToTicks, 1)
      ..primarySlot(sl, 24);

    final controller = _MutableController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 200,
          height: 60,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    final slider = tester.widget<Slider>(find.byType(Slider));
    expect(slider.divisions, NvSliderPolicy.sliderMaxRenderedTicks - 1);
  });

  testWidgets('NvFluidSliderWidget settles Stretch(0.0) on mid-drag disable and dispose', (tester) async {
    SceneReader buildScene({required bool disabled}) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 220, 60));
      final sl = b.node(const Rect.fromLTWH(20, 10, 160, 36), parent: root);
      b
        ..pinSlot(_sliderShape, 24)
        ..f32(_sliderShape, sl, SliderTable.value, 50)
        ..f32(_sliderShape, sl, SliderTable.min, 0)
        ..f32(_sliderShape, sl, SliderTable.max, 100)
        ..bits(_sliderShape, sl, SliderTable.style, NvSliderStyle.fluid)
        ..bits(_sliderShape, sl, SliderTable.disabled, disabled ? 1 : 0)
        ..primarySlot(sl, 24);
      return b.build();
    }

    final controller = _MutableController(buildScene(disabled: false));
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 220,
          height: 60,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    // Drag past right edge to induce positive stretch, then disable mid-drag.
    final gesture = await tester.startGesture(const Offset(100, 28));
    await gesture.moveTo(const Offset(215, 28));
    await tester.pump(const Duration(milliseconds: 50));

    final beforeDisable = controller.dispatched
        .where((e) => e.table == SliderTable.key && e.event == SliderTable.eventStretch)
        .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
        .toList();
    expect(beforeDisable.any((v) => v > 0.0), isTrue);

    controller.updateScene(buildScene(disabled: true));
    await tester.pump();
    await tester.pump();

    final afterDisable = controller.dispatched
        .where((e) => e.table == SliderTable.key && e.event == SliderTable.eventStretch)
        .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
        .toList();
    expect(afterDisable.last, closeTo(0.0, 1e-4));
    await gesture.up();
    await tester.pumpAndSettle();

    // Re-enable, stretch again, then unmount (dispose) mid-drag -> settles Stretch(0.0).
    controller.dispatched.clear();
    controller.updateScene(buildScene(disabled: false));
    await tester.pump();

    final gesture2 = await tester.startGesture(const Offset(100, 28));
    await gesture2.moveTo(const Offset(215, 28));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();

    final afterDispose = controller.dispatched
        .where((e) => e.table == SliderTable.key && e.event == SliderTable.eventStretch)
        .map((e) => decodeSliderValueBits(e.rawPayload![0])!)
        .toList();
    expect(afterDispose.any((v) => v > 0.0), isTrue);
    expect(afterDispose.last, closeTo(0.0, 1e-4));
    await gesture2.up();
  });

  test('NvSliderTablePainter fluid style honors dark colorScheme track and paints neutral anchor marker',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvSliderTablePainter()]);
    addTearDown(painter.dispose);

    final b = SceneBuilder();
    final r = b.node(const Rect.fromLTWH(0, 0, 160, 28));
    final sl = b.node(const Rect.fromLTWH(0, 0, 160, 28), parent: r);
    b
      ..pinSlot(_sliderShape, 24)
      ..f32(_sliderShape, sl, SliderTable.value, 0)
      ..f32(_sliderShape, sl, SliderTable.min, -50)
      ..f32(_sliderShape, sl, SliderTable.max, 50)
      ..bits(_sliderShape, sl, SliderTable.style, NvSliderStyle.fluid)
      ..optBits(_sliderShape, sl, SliderTable.neutralValue, f32ToBits(0.0))
      ..bits(visualShape, sl, VisualTable.colorScheme, NvColorSchemeHint.dark)
      ..primarySlot(sl, 24);

    final rgba = await _renderRgba(b.tree(), painter, 160, 28);
    // Inactive track in dark mode uses #334155 (51, 65, 85), not light #E2E8F0.
    final trackOff = ((14 * 160) + 30) * 4;
    expect(
      (rgba.getUint8(trackOff), rgba.getUint8(trackOff + 1), rgba.getUint8(trackOff + 2)),
      (0x33, 0x41, 0x55),
    );
    // Neutral marker at 50% (x=80) is visibly lighter than the dark track even when value == neutral.
    final markerOff = ((14 * 160) + 80) * 4;
    expect(rgba.getUint8(markerOff), greaterThan(0x80));
    expect(rgba.getUint8(markerOff + 1), greaterThan(0x80));
    expect(rgba.getUint8(markerOff + 2), greaterThan(0x80));
  });

  testWidgets('NvSliderFlutterOverlay propagates dark colorScheme and host ThemeData.dark() to NvFluidSliderWidget',
      (tester) async {
    SceneReader buildScene(int colorScheme) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 200, 60));
      final sl = b.node(const Rect.fromLTWH(10, 10, 180, 36), parent: root);
      b
        ..pinSlot(_sliderShape, 24)
        ..f32(_sliderShape, sl, SliderTable.value, 50)
        ..f32(_sliderShape, sl, SliderTable.min, 0)
        ..f32(_sliderShape, sl, SliderTable.max, 100)
        ..bits(_sliderShape, sl, SliderTable.style, NvSliderStyle.fluid)
        ..bits(visualShape, sl, VisualTable.colorScheme, colorScheme)
        ..primarySlot(sl, 24);
      return b.build();
    }

    final controller = _MutableController(buildScene(NvColorSchemeHint.auto));
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData.dark(),
        home: SizedBox(
          width: 200,
          height: 60,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvSliderTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvSliderFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    final fluidDarkAuto = tester.widget<NvFluidSliderWidget>(find.byType(NvFluidSliderWidget));
    expect(fluidDarkAuto.isDark, isTrue);
    expect(fluidDarkAuto.trackColor, nvColor(nvSliderDarkTrackRgba));

    // Explicit light colorScheme overrides dark host theme.
    controller.updateScene(buildScene(NvColorSchemeHint.light));
    await tester.pump();
    final fluidExplicitLight = tester.widget<NvFluidSliderWidget>(find.byType(NvFluidSliderWidget));
    expect(fluidExplicitLight.isDark, isFalse);
    expect(fluidExplicitLight.trackColor, nvColor(NvSliderPolicy.sliderTrackRgba));
  });
}
