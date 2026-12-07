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
  });
}
