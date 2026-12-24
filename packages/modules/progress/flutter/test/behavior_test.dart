import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_progress_flutter/nativeview_progress_flutter.dart';

final _progressShape = TableShape(
  ProgressTable.key,
  ProgressTable.words,
  !ProgressTable.dense,
  ProgressTable.defaults,
);

final class _FakeCanvasController extends ChangeNotifier implements NvCanvasController {
  _FakeCanvasController(this._scene);

  final SceneReader _scene;
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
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
      'NvProgressFlutterOverlay mounts LinearProgressIndicator for determinate, countsDown, indeterminate, timer, tint, Visual.background, and Semantics',
      (tester) async {
    var now = 1025;
    final blue = packRgba(37, 99, 235);
    final trackGray = packRgba(226, 232, 240);
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 240, 180));
    final det = b.node(const Rect.fromLTWH(10, 10, 160, 12), parent: root);
    final cd = b.node(const Rect.fromLTWH(10, 40, 160, 12), parent: root);
    final indet = b.node(const Rect.fromLTWH(10, 70, 160, 12), parent: root);
    final timer = b.node(const Rect.fromLTWH(10, 100, 160, 12), parent: root);

    b
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, det, ProgressTable.value, 50)
      ..f32(_progressShape, det, ProgressTable.total, 100)
      ..optBits(_progressShape, det, ProgressTable.tint, blue)
      ..bits(visualShape, det, VisualTable.background, trackGray)
      ..str(a11yShape, det, AccessibilityTable.label, 'Upload Progress')
      ..str(a11yShape, det, AccessibilityTable.hint, 'Uploading archive')
      ..primarySlot(det, 26)
      ..f32(_progressShape, cd, ProgressTable.value, 25)
      ..f32(_progressShape, cd, ProgressTable.total, 100)
      ..bits(_progressShape, cd, ProgressTable.countsDown, 1)
      ..primarySlot(cd, 26)
      ..bits(_progressShape, indet, ProgressTable.indeterminate, 1)
      ..optBits(_progressShape, indet, ProgressTable.tint, blue)
      ..primarySlot(indet, 26)
      ..i64(_progressShape, timer, ProgressTable.timerStartS, 1000)
      ..i64(_progressShape, timer, ProgressTable.timerEndS, 1100)
      ..primarySlot(timer, 26);

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    final semHandle = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 240,
            height: 180,
            child: NvCanvasView(
              controller: controller,
              tablePainters: <NvTablePainter>[NvProgressTablePainter.fixedNow(1025)],
              overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
                NvProgressFlutterOverlay(
                  nowEpochSeconds: () => now,
                  tickInterval: const Duration(milliseconds: 50),
                ),
              ],
            ),
          ),
        ),
      );
      await tester.pump();

      final bars = tester.widgetList<LinearProgressIndicator>(find.byType(LinearProgressIndicator)).toList();
      expect(bars.length, 4);
      expect(bars[0].value, closeTo(0.5, 0.001));
      expect(bars[0].color, nvColor(blue));
      expect(bars[0].backgroundColor, nvColor(trackGray));
      expect(bars[1].value, closeTo(0.75, 0.001));
      expect(bars[2].value, isNull);
      expect(bars[3].value, closeTo(0.25, 0.001));
      expect(find.bySemanticsLabel('Upload Progress'), findsOneWidget);

      // Advance clock and pump one tick interval -> timer indicator advances to 0.80.
      now = 1080;
      await tester.pump(const Duration(milliseconds: 60));
      final updatedBars =
          tester.widgetList<LinearProgressIndicator>(find.byType(LinearProgressIndicator)).toList();
      expect(updatedBars[3].value, closeTo(0.80, 0.001));

      // Dispose widget cleanly cancels timer before test teardown.
      await tester.pumpWidget(const SizedBox.shrink());
    } finally {
      semHandle.dispose();
    }
  });

  testWidgets('NvProgressFlutterOverlay defers when visual children exist', (tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 60));
    final composite = b.node(const Rect.fromLTWH(10, 10, 140, 24), parent: root);
    final child = b.node(const Rect.fromLTWH(14, 12, 80, 20), parent: composite);
    b
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, composite, ProgressTable.value, 50)
      ..f32(_progressShape, composite, ProgressTable.total, 100)
      ..primarySlot(composite, 26)
      ..str(textShape, child, TextTable.text, 'CustomProgress');

    final controller = _FakeCanvasController(b.build());
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 200,
          height: 60,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[NvProgressTablePainter.fixedNow(1000)],
            overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[NvProgressFlutterOverlay.fixedNow(1000)],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.byType(LinearProgressIndicator), findsNothing);
  });

  test('NvProgressTablePainter ownsBoxChrome, defers on visual children, and never double-applies Visual.opacity',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvProgressTablePainter.fixedNow(1000)]);
    addTearDown(painter.dispose);

    // Explicit Visual.opacity = 0.5 with opaque blue fill: alpha at (25, 10) must be ~128, not ~64.
    final b1 = SceneBuilder();
    final r1 = b1.node(const Rect.fromLTWH(0, 0, 100, 20));
    final p1 = b1.node(const Rect.fromLTWH(0, 0, 100, 20), parent: r1);
    b1
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, p1, ProgressTable.value, 50)
      ..f32(_progressShape, p1, ProgressTable.total, 100)
      ..optBits(_progressShape, p1, ProgressTable.tint, packRgba(37, 99, 235))
      ..bits(visualShape, p1, VisualTable.background, packRgba(255, 0, 0))
      ..f32(visualShape, p1, VisualTable.opacity, 0.5)
      ..primarySlot(p1, 26);
    final rgba1 = await _renderRgba(b1.tree(), painter, 100, 20);
    final fillAlpha = rgba1.getUint8(((10 * 100) + 25) * 4 + 3);
    expect(fillAlpha, inInclusiveRange(120, 136), reason: 'Visual.opacity must be applied once, not squared');

    // When overlay owns box chrome (suppressed + chromeOwned), NvScenePainter draws 0 pixels.
    final rgbaSuppressed = await _renderRgba(
      b1.tree(),
      painter,
      100,
      20,
      suppressedNodes: <int>{p1},
      chromeOwnedNodes: <int>{p1},
    );
    expect(_countOpaque(rgbaSuppressed), 0, reason: 'ownsBoxChrome skips canvas background/border beneath overlay');

    // Visual-children deferral in painter (and inline children are ignored).
    final b2 = SceneBuilder();
    final r2 = b2.node(const Rect.fromLTWH(0, 0, 100, 20));
    final p2 = b2.node(const Rect.fromLTWH(0, 0, 100, 20), parent: r2);
    b2.node(const Rect.fromLTWH(4, 4, 20, 12), parent: p2);
    b2
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, p2, ProgressTable.value, 50)
      ..f32(_progressShape, p2, ProgressTable.total, 100)
      ..primarySlot(p2, 26);
    expect(_countOpaque(await _renderRgba(b2.tree(), painter, 100, 20)), 0);

    // Explicit Visual.background overrides track color in NvProgressTablePainter (matching overlay).
    final b3 = SceneBuilder();
    final r3 = b3.node(const Rect.fromLTWH(0, 0, 100, 20));
    final p3 = b3.node(const Rect.fromLTWH(0, 0, 100, 20), parent: r3);
    b3
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, p3, ProgressTable.value, 25)
      ..f32(_progressShape, p3, ProgressTable.total, 100)
      ..optBits(_progressShape, p3, ProgressTable.tint, packRgba(37, 99, 235))
      ..bits(visualShape, p3, VisualTable.background, packRgba(226, 232, 240))
      ..primarySlot(p3, 26);
    final rgba3 = await _renderRgba(b3.tree(), painter, 100, 20);
    final trackOff = ((10 * 100) + 75) * 4;
    expect(
      (rgba3.getUint8(trackOff), rgba3.getUint8(trackOff + 1), rgba3.getUint8(trackOff + 2), rgba3.getUint8(trackOff + 3)),
      (226, 232, 240, 255),
    );

    // Inline child does not suppress NvProgressTablePainter.
    final b4 = SceneBuilder();
    final r4 = b4.node(const Rect.fromLTWH(0, 0, 100, 20));
    final p4 = b4.node(const Rect.fromLTWH(0, 0, 100, 20), parent: r4);
    b4.node(const Rect.fromLTWH(4, 4, 20, 12), parent: p4, inline: true);
    b4
      ..pinSlot(_progressShape, 26)
      ..f32(_progressShape, p4, ProgressTable.value, 50)
      ..f32(_progressShape, p4, ProgressTable.total, 100)
      ..optBits(_progressShape, p4, ProgressTable.tint, packRgba(37, 99, 235))
      ..primarySlot(p4, 26);
    expect(_countOpaque(await _renderRgba(b4.tree(), painter, 100, 20)), greaterThan(100));
  });
}
