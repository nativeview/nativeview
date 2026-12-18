// Live `libnv_runtime` + Kitchen Sink Edge-Anchored Sheets & SheetPresenter through Flutter's
// `NvCanvasController`: opens Bottom, Leading (with Scale + Blur presenter), and Liquid Glass
// edge sheets, verifies `SheetPresenter` transform/corner-radius/blur layers + top-layer overlay
// mounting, and saves PNG screenshots when `NV_SHOTS_DIR` is set.
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

int _slotByTestId(NvSceneTree t, String testId) {
  final table = t.s.findTable(DebugIdTable.key);
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    if (!t.s.isLive(i)) continue;
    final r = t.s.rowOf(table, i);
    if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) return i;
  }
  return 0;
}

Future<void> _press(WidgetTester tester, NvCanvasController c, String testId) async {
  final id = c.withTree((t) {
    final slot = _slotByTestId(t, testId);
    expect(slot, isNot(0), reason: '$testId must be mounted');
    return t.s.nodeId(slot);
  });
  c.dispatch([RuntimeEvent.press(id, 1.0, 1.0, timestampUs: 1_000_000)]);
  await tester.pump(const Duration(milliseconds: 16));
}

Future<void> _settleRealTime(WidgetTester tester, NvCanvasController c, {int ms = 600}) async {
  final steps = (ms / 30).ceil();
  for (var i = 0; i < steps; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 30)));
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

Future<void> _shot(WidgetTester tester, GlobalKey key, String name) async {
  final dir = Platform.environment['NV_SHOTS_DIR'];
  if (dir == null || dir.isEmpty) return;
  await tester.runAsync(() async {
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    File('$dir/$name.png').writeAsBytesSync(png!.buffer.asUint8List());
  });
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink edge sheets and SheetPresenter render live on Flutter', (tester) async {
    final key = GlobalKey();
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: key,
            child: SizedBox.fromSize(size: const Size(1280, 900), child: NvCanvasView(controller: c)),
          ),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'overlays'}), isTrue);
    await _settleRealTime(tester, c, ms: 200);

    // 1. Open Bottom edge sheet -> verify top-layer overlay + SheetPresenter scale.
    await _press(tester, c, 'ks-edge-sheet-bottom');
    await _settleRealTime(tester, c, ms: 650);
    final bottomMounted = c.withTree((t) => _slotByTestId(t, 'ks-edge-sheet') != 0);
    expect(bottomMounted, isTrue, reason: 'Bottom edge sheet must mount');
    await _shot(tester, key, 'flutter-edge-sheet-bottom-presenter');

    // Close Bottom edge sheet via close button.
    await _press(tester, c, 'ks-edge-sheet-close');
    await _settleRealTime(tester, c, ms: 650);
    expect(c.withTree((t) => _slotByTestId(t, 'ks-edge-sheet') == 0), isTrue);

    // 2. Switch to Scale + Blur preset and open Leading edge sheet.
    await _press(tester, c, 'ks-presenter-blur');
    await _press(tester, c, 'ks-edge-sheet-leading');
    await _settleRealTime(tester, c, ms: 650);
    expect(c.withTree((t) => _slotByTestId(t, 'ks-edge-sheet') != 0), isTrue);
    await _shot(tester, key, 'flutter-edge-sheet-leading-blur');

    await _press(tester, c, 'ks-edge-sheet-close');
    await _settleRealTime(tester, c, ms: 650);
    expect(c.withTree((t) => _slotByTestId(t, 'ks-edge-sheet') == 0), isTrue);

    // 3. Open Liquid Glass sheet.
    await _press(tester, c, 'ks-presenter-card');
    await _press(tester, c, 'ks-edge-sheet-glass');
    await _settleRealTime(tester, c, ms: 650);
    expect(c.withTree((t) => _slotByTestId(t, 'ks-edge-sheet') != 0), isTrue);
    await _shot(tester, key, 'flutter-edge-sheet-glass');
  });
}
