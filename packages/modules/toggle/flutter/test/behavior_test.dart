import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_toggle_flutter/nativeview_toggle_flutter.dart';

final _toggleShape = TableShape(
  ToggleTable.key,
  ToggleTable.words,
  !ToggleTable.dense,
  ToggleTable.defaults,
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
      'NvToggleFlutterOverlay mounts Switch.adaptive, honors tint/a11y/disabled/ancestor-disabled, absorbs disabled taps, and dispatches press',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 260));
    final swOn = b.node(const Rect.fromLTWH(10, 10, 70, 44), parent: root);
    final swOff = b.node(const Rect.fromLTWH(10, 64, 70, 44), parent: root);
    final swDisabled = b.node(const Rect.fromLTWH(10, 118, 70, 44), parent: root);
    final disabledGroup = b.node(const Rect.fromLTWH(10, 172, 90, 56), parent: root);
    final swInherited = b.node(const Rect.fromLTWH(10, 176, 70, 44), parent: disabledGroup);

    final green = packRgba(34, 197, 94);
    b
      ..pinSlot(_toggleShape, 24)
      ..bits(_toggleShape, swOn, ToggleTable.checked, 1)
      ..str(_toggleShape, swOn, ToggleTable.label, 'Airplane')
      ..optBits(_toggleShape, swOn, ToggleTable.tint, green)
      ..str(a11yShape, swOn, AccessibilityTable.label, 'Airplane Mode')
      ..str(a11yShape, swOn, AccessibilityTable.hint, 'Toggles radios')
      ..primarySlot(swOn, 24)
      ..bits(_toggleShape, swOff, ToggleTable.checked, 0)
      ..primarySlot(swOff, 24)
      ..bits(_toggleShape, swDisabled, ToggleTable.checked, 1)
      ..bits(_toggleShape, swDisabled, ToggleTable.disabled, 1)
      ..primarySlot(swDisabled, 24)
      ..bits(interactionShape, disabledGroup, InteractionTable.disabled, 1)
      ..bits(_toggleShape, swInherited, ToggleTable.checked, 0)
      ..primarySlot(swInherited, 24);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 240,
            height: 260,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvToggleTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvToggleFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      final switches = tester.widgetList<Switch>(find.byType(Switch)).toList();
      expect(switches.length, 4);
      expect(switches[0].value, isTrue);
      expect(switches[0].activeTrackColor, nvColor(green));
      expect(switches[0].activeThumbColor, Colors.white);
      expect(switches[1].value, isFalse);
      expect(switches[2].onChanged, isNull);
      expect(switches[3].onChanged, isNull);
      expect(find.bySemanticsLabel('Airplane Mode'), findsOneWidget);

      // Tap enabled switches -> dispatches RuntimeEvent.press with center coordinates.
      await tester.tapAt(const Offset(45, 32));
      await tester.tapAt(const Offset(45, 86));
      // Disabled and ancestor-disabled switches absorb hits without falling through to RenderNvCanvas.
      await tester.tapAt(const Offset(45, 140));
      await tester.tapAt(const Offset(45, 198));
      await tester.pump();
    } finally {
      semHandle.dispose();
    }

    final presses = controller.dispatched
        .where((e) => e.table == InteractionTable.key && e.event == InteractionTable.eventPress)
        .toList();
    expect(presses.length, 2);
    expect(presses[0].nodeId, swOn);
    expect(presses[0].x, closeTo(45.0, 0.1));
    expect(presses[0].y, closeTo(32.0, 0.1));
    expect(presses[1].nodeId, swOff);
    expect(
      controller.rawPointerEvents,
      isEmpty,
      reason: 'disabled toggles must absorb hits instead of falling through to RenderNvCanvas',
    );
  });

  testWidgets('NvToggleFlutterOverlay defers when visual children exist', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 80));
    final composite = b.node(const Rect.fromLTWH(10, 10, 80, 40), parent: root);
    final child = b.node(const Rect.fromLTWH(16, 16, 40, 24), parent: composite);
    b
      ..pinSlot(_toggleShape, 24)
      ..bits(_toggleShape, composite, ToggleTable.checked, 1)
      ..primarySlot(composite, 24)
      ..str(textShape, child, TextTable.text, 'CustomToggle');

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 200,
          height: 80,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvToggleTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvToggleFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(Switch), findsNothing);
  });

  test('NvToggleTablePainter ownsBoxChrome and never double-applies Visual.opacity', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvToggleTablePainter()]);
    addTearDown(painter.dispose);

    // Explicit Visual.opacity = 0.5 with disabled=true: alpha on checked track must be ~128, not ~64.
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 100, 50));
    final t1 = b1.node(const Rect.fromLTWH(0, 0, 100, 50), parent: r1);
    b1
      ..pinSlot(_toggleShape, 24)
      ..bits(_toggleShape, t1, ToggleTable.checked, 1)
      ..bits(_toggleShape, t1, ToggleTable.disabled, 1)
      ..optBits(_toggleShape, t1, ToggleTable.tint, packRgba(34, 197, 94))
      ..bits(visualShape, t1, VisualTable.background, packRgba(255, 0, 0))
      ..f32(visualShape, t1, VisualTable.opacity, 0.5)
      ..primarySlot(t1, 24);
    final rgba1 = await _renderRgba(b1.tree(), painter, 100, 50);
    // Checked track at (28, 25): explicit Visual.opacity=0.5 applied once -> ~128 alpha.
    final trackAlpha = rgba1.getUint8(((25 * 100) + 28) * 4 + 3);
    expect(trackAlpha, inInclusiveRange(120, 136), reason: 'Visual.opacity must be applied once, not squared');

    // When overlay owns box chrome (suppressed + chromeOwned), NvScenePainter draws 0 background/border pixels.
    final rgbaSuppressed = await _renderRgba(
      b1.tree(),
      painter,
      100,
      50,
      suppressedNodes: <int>{t1},
      chromeOwnedNodes: <int>{t1},
    );
    expect(_countOpaque(rgbaSuppressed), 0, reason: 'ownsBoxChrome skips canvas background/border beneath overlay');
  });
}
