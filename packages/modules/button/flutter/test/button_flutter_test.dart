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

final class _FakeCanvasController extends ChangeNotifier implements NvCanvasController {
  _FakeCanvasController(this._scene);

  SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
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

Future<int> _countOpaquePixels(NvSceneTree tree, NvScenePainter painter, int w, int h) async {
  final rec = ui.PictureRecorder();
  final canvas = Canvas(rec, Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()));
  painter.paint(canvas, tree, Offset.zero);
  final pic = rec.endRecording();
  final img = await pic.toImage(w, h);
  final bytes = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  img.dispose();
  pic.dispose();
  var count = 0;
  for (var i = 3; i < bytes.lengthInBytes; i += 4) {
    if (bytes.getUint8(i) > 0) count++;
  }
  return count;
}

void main() {
  testWidgets('NvButtonFlutterOverlay mounts all 4 Material button types and dispatches RuntimeEvent.press',
      (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 300));
    final primary = b.node(const Rect.fromLTWH(10, 10, 120, 38), parent: root);
    final secondary = b.node(const Rect.fromLTWH(10, 56, 120, 38), parent: root);
    final outline = b.node(const Rect.fromLTWH(10, 102, 120, 38), parent: root);
    final ghost = b.node(const Rect.fromLTWH(10, 148, 120, 38), parent: root);
    final disabled = b.node(const Rect.fromLTWH(10, 194, 120, 38), parent: root);
    final loading = b.node(const Rect.fromLTWH(10, 240, 120, 38), parent: root);

    b
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, primary, ButtonTable.label, 'Save')
      ..bits(_buttonShape, primary, ButtonTable.variant, NvButtonVariant.primary)
      ..bits(_buttonShape, primary, ButtonTable.size, NvButtonSize.md)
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
      ..primarySlot(loading, 20);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    // Mount under bare Directionality (matching standard-flutter's non-MaterialApp tests) to verify
    // Material buttons render cleanly without requiring a Scaffold/MaterialApp ancestor.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 300,
          height: 300,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvButtonTablePainter()],
            overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[NvButtonFlutterOverlay()],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(FilledButton), findsNWidgets(4)); // primary + secondary(tonal) + disabled + loading
    expect(find.byType(OutlinedButton), findsOneWidget);
    expect(find.byType(TextButton), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.text('Save'), findsOneWidget);
    expect(find.text('Cancel'), findsOneWidget);
    expect(find.text('Details'), findsOneWidget);
    expect(find.text('Skip'), findsOneWidget);
    expect(find.text('Locked'), findsOneWidget);

    await tester.tap(find.text('Save'));
    await tester.tap(find.text('Cancel'));
    await tester.tap(find.text('Details'));
    await tester.tap(find.text('Skip'));
    await tester.tap(find.text('Locked'), warnIfMissed: false);
    await tester.tap(find.byType(CircularProgressIndicator), warnIfMissed: false);
    await tester.pump();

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

  test('NvButtonTablePainter paints non-empty pixels for normal and loading buttons and defers on visual children',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvButtonTablePainter()]);
    addTearDown(painter.dispose);

    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn1 = b1.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r1);
    b1
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn1, ButtonTable.label, 'Confirm')
      ..bits(_buttonShape, btn1, ButtonTable.variant, NvButtonVariant.primary)
      ..primarySlot(btn1, 20);
    final normalPixels = await _countOpaquePixels(b1.tree(), painter, 160, 60);
    expect(normalPixels, greaterThan(1000));

    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn2 = b2.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r2);
    b2
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn2, ButtonTable.label, 'Loading')
      ..bits(_buttonShape, btn2, ButtonTable.variant, NvButtonVariant.outline)
      ..bits(_buttonShape, btn2, ButtonTable.loading, 1)
      ..primarySlot(btn2, 20);
    final loadingPixels = await _countOpaquePixels(b2.tree(), painter, 160, 60);
    expect(loadingPixels, greaterThan(100));

    final b3 = SceneBuilder();
    final r3 = b3.node(const Rect.fromLTWH(0, 0, 160, 60));
    final btn3 = b3.node(const Rect.fromLTWH(10, 10, 120, 38), parent: r3);
    b3.node(const Rect.fromLTWH(15, 15, 20, 20), parent: btn3);
    b3
      ..pinSlot(_buttonShape, 20)
      ..str(_buttonShape, btn3, ButtonTable.label, 'Deferred')
      ..bits(_buttonShape, btn3, ButtonTable.variant, NvButtonVariant.primary)
      ..primarySlot(btn3, 20);
    final deferredPixels = await _countOpaquePixels(b3.tree(), painter, 160, 60);
    expect(deferredPixels, 0);
  });
}
