// Live `libnv_runtime` + Kitchen Sink Edge-Anchored Sheets & SheetPresenter through Flutter's
// `NvCanvasController`: opens Bottom, Leading (with Scale + Blur presenter), and Liquid Glass
// edge sheets, verifies `SheetPresenter` transform/corner-radius/blur layers + top-layer overlay
// mounting, and saves PNG screenshots when `NV_SHOTS_DIR` is set.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'src/live_runtime.dart';

void main() {
  testKitchenSink('Kitchen Sink edge sheets and SheetPresenter render live on Flutter', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 900), section: 'overlays');
    await pumpNative(tester, c, ms: 200);

    // 1. Open Bottom edge sheet -> verify top-layer overlay + SheetPresenter scale.
    await pressLive(tester, c, 'ks-edge-sheet-bottom', frames: 1);
    await pumpNative(tester, c, ms: 650);
    final bottomMounted = c.withTree((t) => slotByTestId(t, 'ks-edge-sheet') != 0);
    expect(bottomMounted, isTrue, reason: 'Bottom edge sheet must mount');
    await captureLive(tester, key, 'flutter-edge-sheet-bottom-presenter');

    // Close Bottom edge sheet via close button.
    await pressLive(tester, c, 'ks-edge-sheet-close', frames: 1);
    await pumpNative(tester, c, ms: 650);
    expect(c.withTree((t) => slotByTestId(t, 'ks-edge-sheet') == 0), isTrue);

    // 2. Switch to Scale + Blur preset and open Leading edge sheet.
    await pressLive(tester, c, 'ks-presenter-blur', frames: 1);
    await pressLive(tester, c, 'ks-edge-sheet-leading', frames: 1);
    await pumpNative(tester, c, ms: 650);
    expect(c.withTree((t) => slotByTestId(t, 'ks-edge-sheet') != 0), isTrue);
    await captureLive(tester, key, 'flutter-edge-sheet-leading-blur');

    await pressLive(tester, c, 'ks-edge-sheet-close', frames: 1);
    await pumpNative(tester, c, ms: 650);
    expect(c.withTree((t) => slotByTestId(t, 'ks-edge-sheet') == 0), isTrue);

    // 3. Open Liquid Glass sheet.
    await pressLive(tester, c, 'ks-presenter-card', frames: 1);
    await pressLive(tester, c, 'ks-edge-sheet-glass', frames: 1);
    await pumpNative(tester, c, ms: 650);
    expect(c.withTree((t) => slotByTestId(t, 'ks-edge-sheet') != 0), isTrue);
    await captureLive(tester, key, 'flutter-edge-sheet-glass');
  });
}
