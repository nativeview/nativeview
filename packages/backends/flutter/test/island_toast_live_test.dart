// Live `libnv_runtime` + Kitchen Sink Display Cutout & Island Toasts through Flutter's
// `NvCanvasView` & `NvCanvasController`:
// 1. Injects a real `MediaQueryData.displayFeatures` cutout + `viewPadding` and verifies
//    `NvCanvasView` pushes `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` so Kitchen Sink reads `Dynamic Island`.
// 2. Triggers Island Info, Action (asserting `Action Hits: 1`), Glass, Rapid Retarget, and
//    simulated Punch-Hole/Notch modes while saving PNG screenshots when `NV_SHOTS_DIR` is set.
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

String _textByTestId(NvSceneTree t, String testId) {
  final slot = slotByTestId(t, testId);
  if (slot == 0) return '';
  final textTable = t.s.findTable(TextTable.key);
  final r = t.s.rowOf(textTable, slot);
  if (r >= 0) return t.s.str(textTable!, r, TextTable.text);
  // Check direct children for Text nodes inside Badges/Buttons.
  final buf = StringBuffer();
  void walk(int s) {
    final tr = t.s.rowOf(textTable, s);
    if (tr >= 0) {
      if (buf.isNotEmpty) buf.write(' ');
      buf.write(t.s.str(textTable!, tr, TextTable.text));
    }
    for (final childId in t.s.children(s)) {
      final cs = t.s.indexOf(childId);
      if (cs > 0 && cs < t.s.nodeCapacity && t.s.isLive(cs)) walk(cs);
    }
  }
  walk(slot);
  return buf.toString();
}

void main() {
  testKitchenSink('Kitchen Sink Display Cutout readout & Island Toasts run live on Flutter', (tester, c) async {
    final key = GlobalKey();
    const viewSize = Size(430, 860);
    tester.view.physicalSize = viewSize;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    // Provide real Flutter DisplayFeature cutout (Dynamic Island) + viewPadding via MediaQuery.
    const mq = MediaQueryData(
      size: viewSize,
      devicePixelRatio: 1.0,
      viewPadding: EdgeInsets.only(top: 59, bottom: 34),
      padding: EdgeInsets.only(top: 59, bottom: 34),
      displayFeatures: <ui.DisplayFeature>[
        ui.DisplayFeature(
          bounds: Rect.fromLTWH(152, 11, 126, 37),
          type: ui.DisplayFeatureType.cutout,
          state: ui.DisplayFeatureState.unknown,
        ),
      ],
    );

    await tester.pumpWidget(
      MediaQuery(
        data: mq,
        child: Directionality(
          textDirection: TextDirection.ltr,
          child: Align(
            alignment: Alignment.topLeft,
            child: RepaintBoundary(
              key: key,
              child: SizedBox.fromSize(size: viewSize, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'overlays'}), isTrue);
    await pumpNative(tester, c, stepMs: 25, ms: 250);

    // 1. Live Flutter MediaQuery DisplayFeature must reach Rust `use_window_display_cutout()`.
    final osReadout = c.withTree((t) => _textByTestId(t, 'ks-cutout-os-readout'));
    expect(osReadout, contains('Dynamic Island'), reason: 'Flutter DisplayFeature cutout must propagate to Rust');
    expect(osReadout, contains('126×37pt'));

    // 2. Trigger Island Toast with Action button out of the Dynamic Island.
    await pressLive(tester, c, 'ks-island-toast-action', frames: 1);
    await pumpNative(tester, c, stepMs: 25, ms: 450);
    final activeCount = c.withTree((t) => _textByTestId(t, 'ks-island-active-count'));
    final vpSlot = c.withTree((t) => slotByTestId(t, 'ks-island-toast-viewport'));
    final shellSlot = c.withTree((t) => slotByTestId(t, 'ks-island-toast-viewport-shell'));
    expect(vpSlot, isNot(0), reason: 'activeCount=$activeCount vpSlot=$vpSlot shellSlot=$shellSlot');
    await captureLive(tester, key, 'flutter-island-toast-dynamic-island');

    // Click the Action ("Undo") button inside the Island Toast and verify Action Hits increments.
    await pressLive(tester, c, 'ks-island-toast-viewport-action', frames: 1);
    await pumpNative(tester, c, stepMs: 25, ms: 250);
    final hitsText = c.withTree((t) => _textByTestId(t, 'ks-island-action-hits'));
    expect(hitsText, contains('Action Hits: 1'));

    // 3. Switch to simulated Punch-Hole + Liquid Glass and trigger Island Success.
    await pressLive(tester, c, 'ks-cutout-mode-punch-hole', frames: 1);
    await pressLive(tester, c, 'ks-island-toast-glass', frames: 1);
    await pressLive(tester, c, 'ks-island-toast-success', frames: 1);
    await pumpNative(tester, c, stepMs: 25, ms: 450);
    await captureLive(tester, key, 'flutter-island-toast-punch-hole-glass');

    // 4. Rapid mid-flight spring retargeting.
    await pressLive(tester, c, 'ks-cutout-mode-dynamic-island', frames: 1);
    await pressLive(tester, c, 'ks-island-toast-retarget', frames: 1);
    await pumpNative(tester, c, stepMs: 25, ms: 90);
    await captureLive(tester, key, 'flutter-island-toast-retarget-midflight');
    await pumpNative(tester, c, stepMs: 25, ms: 450);
    await captureLive(tester, key, 'flutter-island-toast-retarget-settled');
  });

  testKitchenSink('an embedded canvas sees the cutout from where it is, also after it moved', (tester, c) async {
    const window = Size(430, 900);
    tester.view.physicalSize = window;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final top = ValueNotifier<double>(20);
    addTearDown(top.dispose);
    await tester.pumpWidget(
      MediaQuery(
        data: const MediaQueryData(
          size: window,
          viewPadding: EdgeInsets.only(top: 59),
          displayFeatures: <ui.DisplayFeature>[
            ui.DisplayFeature(
              bounds: Rect.fromLTWH(152, 11, 126, 37),
              type: ui.DisplayFeatureType.cutout,
              state: ui.DisplayFeatureState.unknown,
            ),
          ],
        ),
        child: Directionality(
          textDirection: TextDirection.ltr,
          child: Align(
            alignment: Alignment.topLeft,
            // Moves the canvas without rebuilding or laying it out.
            child: AnimatedBuilder(
              animation: top,
              builder: (_, child) => Transform.translate(offset: Offset(10, top.value), child: child),
              child: SizedBox(width: 400, height: 700, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'overlays'}), isTrue);
    await pumpNative(tester, c, stepMs: 25, ms: 250);
    String readout() => c.withTree((t) => _textByTestId(t, 'ks-cutout-os-readout'));
    // The pill's lower 28 points, from the canvas's own corner.
    expect(readout(), contains('(142, 0) 126×28pt'));

    top.value = 40;
    await tester.pump();
    await pumpNative(tester, c, stepMs: 25, ms: 250);
    expect(readout(), contains('(142, 0) 126×8pt'));

    top.value = 100;
    await tester.pump();
    await pumpNative(tester, c, stepMs: 25, ms: 250);
    expect(readout(), isNot(contains('Dynamic Island')), reason: 'the canvas is clear of the cutout');
  });
}
