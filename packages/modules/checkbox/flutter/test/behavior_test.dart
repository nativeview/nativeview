import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_checkbox_flutter/nativeview_checkbox_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _checkboxShape = TableShape(
  CheckboxTable.key,
  CheckboxTable.words,
  !CheckboxTable.dense,
  CheckboxTable.defaults,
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
      'NvCheckboxFlutterOverlay mounts tristate Checkbox, wires Semantics onTap, absorbs disabled hits, and handles full-rect taps',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 280));
    final cbOn = b.node(const Rect.fromLTWH(10, 10, 60, 44), parent: root);
    final cbOff = b.node(const Rect.fromLTWH(10, 64, 60, 44), parent: root);
    final cbMixed = b.node(const Rect.fromLTWH(10, 118, 60, 44), parent: root);
    final cbDisabled = b.node(const Rect.fromLTWH(10, 172, 60, 44), parent: root);
    final disabledGroup = b.node(const Rect.fromLTWH(10, 224, 80, 50), parent: root);
    final cbInherited = b.node(const Rect.fromLTWH(10, 226, 60, 44), parent: disabledGroup);

    final green = packRgba(16, 185, 129);
    b
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, cbOn, CheckboxTable.state, NvCheckboxState.checked)
      ..str(_checkboxShape, cbOn, CheckboxTable.label, 'Fallback')
      ..optBits(_checkboxShape, cbOn, CheckboxTable.tint, green)
      ..str(a11yShape, cbOn, AccessibilityTable.label, 'Accept Terms')
      ..str(a11yShape, cbOn, AccessibilityTable.hint, 'Required to continue')
      ..primarySlot(cbOn, 24)
      ..bits(_checkboxShape, cbOff, CheckboxTable.state, NvCheckboxState.unchecked)
      ..primarySlot(cbOff, 24)
      ..bits(_checkboxShape, cbMixed, CheckboxTable.state, NvCheckboxState.indeterminate)
      ..str(_checkboxShape, cbMixed, CheckboxTable.label, 'Select all')
      ..primarySlot(cbMixed, 24)
      ..bits(_checkboxShape, cbDisabled, CheckboxTable.state, NvCheckboxState.checked)
      ..bits(_checkboxShape, cbDisabled, CheckboxTable.disabled, 1)
      ..primarySlot(cbDisabled, 24)
      ..bits(interactionShape, disabledGroup, InteractionTable.disabled, 1)
      ..bits(_checkboxShape, cbInherited, CheckboxTable.state, NvCheckboxState.unchecked)
      ..primarySlot(cbInherited, 24);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 240,
            height: 280,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvCheckboxTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvCheckboxFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      final boxes = tester.widgetList<Checkbox>(find.byType(Checkbox)).toList();
      expect(boxes.length, 5);
      expect(boxes[0].tristate, isTrue);
      expect(boxes[0].value, isTrue);
      expect(boxes[1].value, isFalse);
      expect(boxes[2].value, isNull);
      expect(boxes[3].onChanged, isNull);
      expect(boxes[4].onChanged, isNull);

      final semFinder = find.bySemanticsLabel('Accept Terms');
      expect(semFinder, findsOneWidget);
      final semNode = tester.getSemantics(semFinder);
      expect(semNode.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
      tester.semantics.tap(find.semantics.byLabel('Accept Terms'));
      await tester.pump();

      // Center tap, margin tap (outside checkbox glyph), and mixed tap.
      await tester.tapAt(const Offset(40, 86));
      await tester.tapAt(const Offset(12, 12));
      await tester.tapAt(const Offset(40, 140));
      // Disabled & ancestor-disabled absorb hits.
      await tester.tapAt(const Offset(40, 194));
      await tester.tapAt(const Offset(40, 248));
      await tester.pump();
    } finally {
      semHandle.dispose();
    }

    final presses = controller.dispatched
        .where((e) => e.table == InteractionTable.key && e.event == InteractionTable.eventPress)
        .toList();
    expect(presses.map((e) => e.nodeId).toList(), <int>[cbOn, cbOff, cbOn, cbMixed]);
    expect(controller.rawPointerEvents, isEmpty);
  });

  testWidgets('NvCheckboxFlutterOverlay honors pointerEvents=none and visual-children deferral',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 180));
    final peNone = b.node(const Rect.fromLTWH(10, 10, 60, 40), parent: root);
    final withInline = b.node(const Rect.fromLTWH(10, 60, 60, 40), parent: root);
    b.node(const Rect.fromLTWH(14, 64, 16, 16), parent: withInline, inline: true);
    final composite = b.node(const Rect.fromLTWH(10, 110, 100, 40), parent: root);
    final child = b.node(const Rect.fromLTWH(16, 116, 40, 24), parent: composite);
    b
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, peNone, CheckboxTable.state, NvCheckboxState.checked)
      ..optBits(interactionShape, peNone, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..primarySlot(peNone, 24)
      ..bits(_checkboxShape, withInline, CheckboxTable.state, NvCheckboxState.unchecked)
      ..primarySlot(withInline, 24)
      ..bits(_checkboxShape, composite, CheckboxTable.state, NvCheckboxState.checked)
      ..primarySlot(composite, 24)
      ..str(textShape, child, TextTable.text, 'Custom');

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 200,
          height: 180,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvCheckboxTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvCheckboxFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(Checkbox), findsNWidgets(2),
        reason: 'inline child keeps Checkbox overlay while visual child defers');
    await tester.tapAt(const Offset(40, 30));
    await tester.pump();
    expect(controller.dispatched.where((e) => e.nodeId == peNone), isEmpty);
    expect(controller.rawPointerEvents, isNotEmpty);
  });

  test('NvCheckboxTablePainter ownsBoxChrome, honors Visual.background, and applies Visual.opacity once',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvCheckboxTablePainter()]);
    addTearDown(painter.dispose);

    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 40, 40));
    final c1 = b1.node(const Rect.fromLTWH(0, 0, 40, 40), parent: r1);
    b1
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, c1, CheckboxTable.state, NvCheckboxState.checked)
      ..bits(_checkboxShape, c1, CheckboxTable.disabled, 1)
      ..optBits(_checkboxShape, c1, CheckboxTable.tint, packRgba(37, 99, 235))
      ..f32(visualShape, c1, VisualTable.opacity, 0.5)
      ..primarySlot(c1, 24);
    final rgba1 = await _renderRgba(b1.tree(), painter, 40, 40);
    // Corner pixel inside box (6, 6): explicit Visual.opacity=0.5 applied once -> ~128 alpha.
    final alpha = rgba1.getUint8(((6 * 40) + 6) * 4 + 3);
    expect(alpha, inInclusiveRange(120, 136));

    // ownsBoxChrome skips canvas painting beneath overlay.
    final rgbaSuppressed = await _renderRgba(
      b1.tree(),
      painter,
      40,
      40,
      suppressedNodes: <int>{c1},
      chromeOwnedNodes: <int>{c1},
    );
    expect(_countOpaque(rgbaSuppressed), 0);

    // Unchecked checkbox honors Visual.background.
    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 40, 40));
    final c2 = b2.node(const Rect.fromLTWH(0, 0, 40, 40), parent: r2);
    b2
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, c2, CheckboxTable.state, NvCheckboxState.unchecked)
      ..bits(visualShape, c2, VisualTable.background, packRgba(240, 180, 90))
      ..primarySlot(c2, 24);
    final rgba2 = await _renderRgba(b2.tree(), painter, 40, 40);
    final off = ((20 * 40) + 20) * 4;
    expect(
      (rgba2.getUint8(off), rgba2.getUint8(off + 1), rgba2.getUint8(off + 2), rgba2.getUint8(off + 3)),
      (240, 180, 90, 255),
    );
  });

  test(
      'NvCheckboxTablePainter preserves square borderRadius=0, uses accent fill on checked+background, caps tiny rects, and dims disabled in one saveLayer',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvCheckboxTablePainter()]);
    addTearDown(painter.dispose);

    // 1. Explicit border_radius=0.0 paired with Visual.background paints square corner pixel (0, 0).
    final bSquare = SceneBuilder();
    final rSquare = bSquare.node(const Rect.fromLTWH(0, 0, 24, 24));
    final cSquare = bSquare.node(const Rect.fromLTWH(0, 0, 24, 24), parent: rSquare);
    bSquare
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, cSquare, CheckboxTable.state, NvCheckboxState.unchecked)
      ..bits(visualShape, cSquare, VisualTable.background, packRgba(240, 180, 90))
      ..f32(visualShape, cSquare, VisualTable.borderRadius, 0.0)
      ..primarySlot(cSquare, 24);
    final rgbaSquare = await _renderRgba(bSquare.tree(), painter, 24, 24);
    expect(rgbaSquare.getUint8(3), 255, reason: 'square corner (0, 0) must be opaque');

    // 2. Checked checkbox with Visual.background still fills active box with accentRgba (matching overlay).
    final accent = packRgba(16, 185, 129);
    final bActive = SceneBuilder();
    final rActive = bActive.node(const Rect.fromLTWH(0, 0, 24, 24));
    final cActive = bActive.node(const Rect.fromLTWH(0, 0, 24, 24), parent: rActive);
    bActive
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, cActive, CheckboxTable.state, NvCheckboxState.checked)
      ..optBits(_checkboxShape, cActive, CheckboxTable.tint, accent)
      ..bits(visualShape, cActive, VisualTable.background, packRgba(240, 180, 90))
      ..primarySlot(cActive, 24);
    final rgbaActive = await _renderRgba(bActive.tree(), painter, 24, 24);
    final cornerOff = ((4 * 24) + 4) * 4;
    expect(
      (rgbaActive.getUint8(cornerOff), rgbaActive.getUint8(cornerOff + 1), rgbaActive.getUint8(cornerOff + 2)),
      (16, 185, 129),
    );

    // 3. Tiny rect (3x3 < 4.0) paints box cleanly without mark overflow or exception.
    final bTiny = SceneBuilder();
    final rTiny = bTiny.node(const Rect.fromLTWH(0, 0, 8, 8));
    final cTiny = bTiny.node(const Rect.fromLTWH(2, 2, 3, 3), parent: rTiny);
    bTiny
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, cTiny, CheckboxTable.state, NvCheckboxState.checked)
      ..optBits(_checkboxShape, cTiny, CheckboxTable.tint, accent)
      ..primarySlot(cTiny, 24);
    final rgbaTiny = await _renderRgba(bTiny.tree(), painter, 8, 8);
    expect(rgbaTiny.getUint8(((3 * 8) + 3) * 4 + 3), 255);
    expect(rgbaTiny.getUint8(3), 0, reason: 'tiny box must not spill outside rect');

    // 4. Implicit disabled dimming (no Visual.opacity): box + indeterminate dash overlap in single saveLayer -> ~128 alpha.
    final bDis = SceneBuilder();
    final rDis = bDis.node(const Rect.fromLTWH(0, 0, 24, 24));
    final cDis = bDis.node(const Rect.fromLTWH(0, 0, 24, 24), parent: rDis);
    bDis
      ..pinSlot(_checkboxShape, 24)
      ..bits(_checkboxShape, cDis, CheckboxTable.state, NvCheckboxState.indeterminate)
      ..bits(_checkboxShape, cDis, CheckboxTable.disabled, 1)
      ..optBits(_checkboxShape, cDis, CheckboxTable.tint, accent)
      ..primarySlot(cDis, 24);
    final rgbaDis = await _renderRgba(bDis.tree(), painter, 24, 24);
    // Center pixel (12, 12) has white dash over green box; single saveLayer keeps alpha ~128 (not ~191).
    final centerAlpha = rgbaDis.getUint8(((12 * 24) + 12) * 4 + 3);
    expect(centerAlpha, inInclusiveRange(120, 136));
  });
}
