import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_button_flutter/nativeview_button_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _buttonShape = TableShape(
  ButtonTable.key,
  ButtonTable.words,
  !ButtonTable.dense,
  ButtonTable.defaults,
);

final _pressableShape = TableShape(
  PressableTable.key,
  PressableTable.words,
  !PressableTable.dense,
  PressableTable.defaults,
);

final class _FakeCanvasController extends ChangeNotifier implements NvCanvasController {
  _FakeCanvasController(this._scene);

  SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final List<RuntimeEvent> rawPointerEvents = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;

  void publish(SceneReader next) {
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
      'NvButtonFlutterOverlay mounts all 4 Material button types, dispatches press, preserves a11y, inherits disabled, and absorbs blocked taps',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 360));
    final primary = b.node(const Rect.fromLTWH(10, 10, 120, 38), parent: root);
    final secondary = b.node(const Rect.fromLTWH(10, 56, 120, 38), parent: root);
    final outline = b.node(const Rect.fromLTWH(10, 102, 120, 38), parent: root);
    final ghost = b.node(const Rect.fromLTWH(10, 148, 120, 38), parent: root);
    final disabled = b.node(const Rect.fromLTWH(10, 194, 120, 38), parent: root);
    final loading = b.node(const Rect.fromLTWH(10, 240, 120, 38), parent: root);
    final disabledGroup = b.node(const Rect.fromLTWH(10, 286, 140, 48), parent: root);
    final inheritedDisabled = b.node(const Rect.fromLTWH(10, 290, 120, 38), parent: disabledGroup);

    b
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, primary, ButtonTable.label, 'Save')
      ..bits(_buttonShape, primary, ButtonTable.variant, NvButtonVariant.primary)
      ..bits(_buttonShape, primary, ButtonTable.size, NvButtonSize.md)
      ..str(a11yShape, primary, AccessibilityTable.label, 'Save Document')
      ..str(a11yShape, primary, AccessibilityTable.hint, 'Writes changes to disk')
      ..bits(visualShape, primary, VisualTable.background, packRgba(124, 58, 237))
      ..f32(visualShape, primary, VisualTable.borderRadius, 14)
      ..bits(typographyShape, primary, TypographyTable.color, packRgba(255, 255, 255))
      ..f32(typographyShape, primary, TypographyTable.fontSize, 16)
      ..bits(typographyShape, primary, TypographyTable.fontWeight, 700)
      ..explicit(typographyShape, primary,
          <FieldSpec>[TypographyTable.color, TypographyTable.fontSize, TypographyTable.fontWeight])
      ..primarySlot(primary, 20)
      ..str(_buttonShape, secondary, ButtonTable.label, 'Cancel')
      ..bits(_buttonShape, secondary, ButtonTable.variant, NvButtonVariant.secondary)
      ..primarySlot(secondary, 20)
      ..str(_buttonShape, outline, ButtonTable.label, 'Details')
      ..bits(_buttonShape, outline, ButtonTable.variant, NvButtonVariant.outline)
      ..optBits(_buttonShape, outline, ButtonTable.tint, packRgba(37, 99, 235))
      ..primarySlot(outline, 20)
      ..str(_buttonShape, ghost, ButtonTable.label, 'Skip')
      ..bits(_buttonShape, ghost, ButtonTable.variant, NvButtonVariant.ghost)
      ..primarySlot(ghost, 20)
      ..str(_buttonShape, disabled, ButtonTable.label, 'Locked')
      ..bits(_buttonShape, disabled, ButtonTable.variant, NvButtonVariant.destructive)
      ..bits(_buttonShape, disabled, ButtonTable.disabled, 1)
      ..primarySlot(disabled, 20)
      ..str(_buttonShape, loading, ButtonTable.label, 'Submitting')
      ..bits(_buttonShape, loading, ButtonTable.variant, NvButtonVariant.primary)
      ..bits(_buttonShape, loading, ButtonTable.loading, 1)
      ..primarySlot(loading, 20)
      ..bits(interactionShape, disabledGroup, InteractionTable.disabled, 1)
      ..str(_buttonShape, inheritedDisabled, ButtonTable.label, 'Inherited')
      ..bits(_buttonShape, inheritedDisabled, ButtonTable.variant, NvButtonVariant.primary)
      ..primarySlot(inheritedDisabled, 20);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 300,
            height: 360,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvButtonTablePainter()],
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvButtonFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      expect(find.byType(FilledButton), findsNWidgets(5));
      expect(find.byType(OutlinedButton), findsOneWidget);
      expect(find.byType(TextButton), findsOneWidget);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
      expect(find.bySemanticsLabel('Save Document'), findsOneWidget);

      await tester.tap(find.text('Save'));
      await tester.tap(find.text('Cancel'));
      await tester.tap(find.text('Details'));
      await tester.tap(find.text('Skip'));
      // Disabled, loading, and ancestor-disabled buttons absorb taps cleanly (no canvas fallthrough).
      await tester.tapAt(const Offset(70, 213)); // Locked
      await tester.tapAt(const Offset(70, 259)); // Submitting (loading)
      await tester.tapAt(const Offset(70, 309)); // Inherited disabled
      await tester.pump();
    } finally {
      semHandle.dispose();
    }

    final presses = controller.dispatched
        .where((e) => e.table == InteractionTable.key && e.event == InteractionTable.eventPress)
        .toList();
    expect(presses.length, 4);
    expect(presses[0].nodeId, primary);
    expect(presses[0].x, closeTo(70.0, 0.1));
    expect(presses[0].y, closeTo(29.0, 0.1));
    expect(presses[1].nodeId, secondary);
    expect(presses[2].nodeId, outline);
    expect(presses[3].nodeId, ghost);
    expect(
      controller.rawPointerEvents,
      isEmpty,
      reason: 'disabled/loading overlays must absorb hits instead of falling through to RenderNvCanvas',
    );
  });

  testWidgets('NvPressableFlutterOverlay dispatches press when enabled and absorbs when loading', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 120));
    final enabledPress = b.node(const Rect.fromLTWH(10, 10, 140, 40), parent: root);
    final loadingPress = b.node(const Rect.fromLTWH(10, 60, 140, 40), parent: root);
    b
      ..pinSlot(_pressableShape, 21)
      ..bits(_pressableShape, enabledPress, PressableTable.role, NvButtonRole.button)
      ..events(interactionShape, enabledPress, InteractionTable.eventsWord, NvInteractionEventSet.press)
      ..str(a11yShape, enabledPress, AccessibilityTable.label, 'Card Action')
      ..primarySlot(enabledPress, 21)
      ..bits(_pressableShape, loadingPress, PressableTable.loading, 1)
      ..primarySlot(loadingPress, 21);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 200,
          height: 120,
          child: NvCanvasView(
            controller: controller,
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvPressableFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    await tester.tapAt(const Offset(80, 30));
    await tester.tapAt(const Offset(80, 80));
    await tester.pump();

    final presses = controller.dispatched
        .where((e) => e.table == InteractionTable.key && e.event == InteractionTable.eventPress)
        .toList();
    expect(presses.length, 1);
    expect(presses[0].nodeId, enabledPress);
    expect(controller.rawPointerEvents, isEmpty);
  });

  testWidgets(
      'NvPressableFlutterOverlay honors pointerEventsNone, read-only onTap == null, and skips non-button ARIA roles',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 220, 180));
    final readOnlyBtn = b.node(const Rect.fromLTWH(10, 10, 160, 40), parent: root);
    final pointerNoneBtn = b.node(const Rect.fromLTWH(10, 60, 160, 40), parent: root);
    final checkboxTrigger = b.node(const Rect.fromLTWH(10, 110, 160, 40), parent: root);

    b
      ..pinSlot(_pressableShape, 21)
      // Read-only Pressable: no InteractionEvent.Press listener bit -> GestureDetector.onTap == null.
      ..bits(_pressableShape, readOnlyBtn, PressableTable.role, NvButtonRole.button)
      ..str(a11yShape, readOnlyBtn, AccessibilityTable.label, 'Read Only Action')
      ..primarySlot(readOnlyBtn, 21)
      // Disabled tooltip child with pointerEvents = None: must wrap in IgnorePointer so canvas receives hover/tap.
      ..bits(_pressableShape, pointerNoneBtn, PressableTable.disabled, 1)
      ..optBits(interactionShape, pointerNoneBtn, InteractionTable.pointerEvents, NvPointerEvents.none)
      ..str(a11yShape, pointerNoneBtn, AccessibilityTable.label, 'Tooltip Disabled Action')
      ..primarySlot(pointerNoneBtn, 21)
      // Non-button ARIA role (Checkbox): overlay must return null so NvCanvasSemanticsAssembler owns checked semantics.
      ..bits(_pressableShape, checkboxTrigger, PressableTable.role, NvButtonRole.button)
      ..optBits(a11yShape, checkboxTrigger, AccessibilityTable.role, NvAriaRole.checkbox)
      ..optBits(a11yShape, checkboxTrigger, AccessibilityTable.checked, NvAriaTriState.trueValue)
      ..str(a11yShape, checkboxTrigger, AccessibilityTable.label, 'Accept Terms')
      ..events(interactionShape, checkboxTrigger, InteractionTable.eventsWord, NvInteractionEventSet.press)
      ..primarySlot(checkboxTrigger, 21);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 220,
            height: 180,
            child: NvCanvasView(
              controller: controller,
              overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvPressableFlutterOverlay()],
            ),
          ),
        ),
      );
      await tester.pump();

      // Only the 2 button-role pressables mount GestureDetector overlays; the Checkbox defers to canvas semantics.
      final detectors = tester.widgetList<GestureDetector>(find.byType(GestureDetector)).toList();
      expect(detectors.length, 2);
      expect(detectors.every((d) => d.onTap == null), isTrue);

      // pointerEventsNone wraps in IgnorePointer(ignoring: true) and lets pointer events pass through to RenderNvCanvas.
      expect(
        find.byWidgetPredicate((w) => w is IgnorePointer && w.ignoring),
        findsAtLeastNWidgets(1),
      );

      // Checkbox semantics come from NvCanvasSemanticsAssembler (checked == true, NOT shadowed by plain button: true).
      final cbSem = find.semantics.byLabel('Accept Terms').evaluate().single;
      expect(cbSem.getSemanticsData().flagsCollection.isChecked, ui.CheckedState.isTrue);
      expect(cbSem.getSemanticsData().flagsCollection.isButton, isFalse);

      await tester.tapAt(const Offset(90, 30)); // read-only button -> no Press dispatched
      await tester.tapAt(const Offset(90, 80)); // pointerEventsNone -> passes through to RenderNvCanvas
      await tester.pump();
    } finally {
      semHandle.dispose();
    }

    expect(controller.dispatched, isEmpty);
    expect(
      controller.rawPointerEvents,
      isNotEmpty,
      reason: 'pointerEventsNone overlay must let pointer events pass through to RenderNvCanvas',
    );
  });

  testWidgets('NvButtonFlutterOverlay defers when visual children exist', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 80));
    final composite = b.node(const Rect.fromLTWH(10, 10, 140, 40), parent: root);
    final child = b.node(const Rect.fromLTWH(16, 16, 100, 24), parent: composite);
    b
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, composite, ButtonTable.label, 'Hidden Fallback')
      ..primarySlot(composite, 20)
      ..str(textShape, child, TextTable.text, 'Custom Child');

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
            tablePainters: <NvTablePainter>[NvButtonTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvButtonFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(FilledButton), findsNothing);
    expect(find.text('Hidden Fallback'), findsNothing);
  });

  test('NvButtonTablePainter skips duplicate box chrome and never double-applies Visual.opacity', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvButtonTablePainter()]);
    addTearDown(painter.dispose);

    // 1. Explicit Visual.opacity = 0.5 with red background: alpha at button center must be ~128, not ~64.
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn1 = b1.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r1);
    b1
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn1, ButtonTable.label, '')
      ..bits(_buttonShape, btn1, ButtonTable.variant, NvButtonVariant.primary)
      ..bits(visualShape, btn1, VisualTable.background, packRgba(255, 0, 0))
      ..f32(visualShape, btn1, VisualTable.opacity, 0.5)
      ..primarySlot(btn1, 20);
    final rgba1 = await _renderRgba(b1.tree(), painter, 160, 60);
    // Center pixel at (70, 29).
    final centerAlpha = rgba1.getUint8(((29 * 160) + 70) * 4 + 3);
    expect(centerAlpha, inInclusiveRange(120, 136), reason: 'Visual.opacity must be applied once, not squared');

    // 2. When overlay owns box chrome (suppressed + chromeOwned), NvScenePainter draws 0 background/border pixels.
    final rgbaSuppressed = await _renderRgba(
      b1.tree(),
      painter,
      160,
      60,
      suppressedNodes: <int>{btn1},
      chromeOwnedNodes: <int>{btn1},
    );
    expect(_countOpaque(rgbaSuppressed), 0, reason: 'ownsBoxChrome skips canvas background/border beneath overlay');

    // 3. Loading dots and visual-child deferral.
    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn2 = b2.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r2);
    b2
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn2, ButtonTable.label, 'Loading')
      ..bits(_buttonShape, btn2, ButtonTable.variant, NvButtonVariant.outline)
      ..bits(_buttonShape, btn2, ButtonTable.loading, 1)
      ..primarySlot(btn2, 20);
    expect(_countOpaque(await _renderRgba(b2.tree(), painter, 160, 60)), greaterThan(100));

    final b3 = SceneBuilder();
    final r3 = b3.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn3 = b3.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r3);
    b3.node(const Rect.fromLTWH(15, 15, 20, 20), parent: btn3);
    b3
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn3, ButtonTable.label, 'Deferred')
      ..bits(_buttonShape, btn3, ButtonTable.variant, NvButtonVariant.primary)
      ..primarySlot(btn3, 20);
    expect(_countOpaque(await _renderRgba(b3.tree(), painter, 160, 60)), 0);
  });
}
