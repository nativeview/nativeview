// Display corner radii inference, MethodChannel override, embedded surface edge-masking,
// and live `NV_EVENT_WINDOW_DISPLAY_CORNERS` emission through Flutter's `NvCanvasView`.
import 'dart:async' show Completer;
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show TargetPlatform, debugDefaultTargetPlatformOverride;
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

Future<void> _settleRealTime(WidgetTester tester, NvCanvasController c, {int ms = 500}) async {
  final steps = (ms / 30).ceil();
  for (var i = 0; i < steps; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 30)));
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

Future<void> _saveShot(WidgetTester tester, GlobalKey key, String name) async {
  final dir = Platform.environment['NV_SHOTS_DIR'];
  if (dir == null || dir.isEmpty) return;
  Directory(dir).createSync(recursive: true);
  await tester.runAsync(() async {
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    File('$dir/$name.png').writeAsBytesSync(png!.buffer.asUint8List());
  });
}

void main() {
  group('inferDisplayCornerRadii & parsePlatformDisplayCorners', () {
    test('infers accurate hardware radii across iOS, macOS, Windows, and Android', () {
      // iPhone 16 Pro (402x874, Dynamic Island top=62) -> 62pt continuous.
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(402, 874),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(top: 62, bottom: 34),
        ),
        const NvDisplayCornerRadiiData.uniform(62.0, continuous: true),
      );

      // iPhone 15 Pro (393x852, Dynamic Island top=59) -> 55pt continuous.
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(393, 852),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(top: 59, bottom: 34),
        ),
        const NvDisplayCornerRadiiData.uniform(55.0, continuous: true),
      );

      // iPhone 14 (390x844, notch top=47) -> 47.33pt continuous.
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(390, 844),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(top: 47, bottom: 34),
        ),
        const NvDisplayCornerRadiiData.uniform(47.33, continuous: true),
      );

      // iPhone 12/13 mini portrait & landscape (notch inset on top or side = 50 -> 44pt vs X = 39pt).
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(375, 812),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(top: 50, bottom: 34),
        ),
        const NvDisplayCornerRadiiData.uniform(44.0, continuous: true),
      );
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(812, 375),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(left: 50, bottom: 21),
        ),
        const NvDisplayCornerRadiiData.uniform(44.0, continuous: true),
      );
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(812, 375),
          devicePixelRatio: 3.0,
          viewPadding: const EdgeInsets.only(left: 44, bottom: 21),
        ),
        const NvDisplayCornerRadiiData.uniform(39.0, continuous: true),
      );

      // iPhone SE (375x667, status bar only) -> square zero.
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(375, 667),
          devicePixelRatio: 2.0,
          viewPadding: const EdgeInsets.only(top: 20),
        ),
        NvDisplayCornerRadiiData.zero,
      );

      // Modern iPads (834x1194, 744x1133) -> 18pt continuous; Split View pane uses physicalScreenSize.
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(834, 1194),
          devicePixelRatio: 2.0,
          viewPadding: const EdgeInsets.only(top: 24, bottom: 20),
        ),
        const NvDisplayCornerRadiiData.uniform(18.0, continuous: true),
      );
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(744, 1133),
          devicePixelRatio: 2.0,
          viewPadding: const EdgeInsets.only(top: 24, bottom: 20),
        ),
        const NvDisplayCornerRadiiData.uniform(18.0, continuous: true),
      );
      expect(
        inferDisplayCornerRadii(
          platform: TargetPlatform.iOS,
          logicalSize: const Size(375, 1194),
          devicePixelRatio: 2.0,
          viewPadding: const EdgeInsets.only(top: 24, bottom: 20),
          physicalScreenSize: const Size(834, 1194),
        ),
        const NvDisplayCornerRadiiData.uniform(18.0, continuous: true),
      );

      // Desktop & Android without a native platform channel fall back to zero (never guess window chrome).
      for (final desktop in const <TargetPlatform>[
        TargetPlatform.macOS,
        TargetPlatform.windows,
        TargetPlatform.linux,
        TargetPlatform.android,
      ]) {
        expect(
          inferDisplayCornerRadii(
            platform: desktop,
            logicalSize: const Size(1280, 800),
            devicePixelRatio: 2.0,
            viewPadding: EdgeInsets.zero,
          ),
          NvDisplayCornerRadiiData.zero,
        );
      }
    });

    test('parses and sanitizes MethodChannel payloads', () {
      expect(
        parsePlatformDisplayCorners(<String, Object?>{
          'topLeft': 44,
          'topRight': 42.5,
          'bottomRight': -5,
          'bottomLeft': double.nan,
          'continuous': false,
        }),
        const NvDisplayCornerRadiiData(
          topLeft: 44,
          topRight: 42.5,
          bottomRight: 0,
          bottomLeft: 0,
          continuous: false,
        ),
      );
      expect(parsePlatformDisplayCorners(null), isNull);
      expect(parsePlatformDisplayCorners(<String, Object?>{'topLeft': 12}), isNull);
    });
  });

  group('NvCanvasView live display corner emission', () {
    late NvCanvasController c;

    setUp(() => c = openKitchenSink());

    tearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(nvDisplayCornersChannel, null);
      debugDefaultTargetPlatformOverride = null;
      if (!c.isDisposed) c.dispose();
    });

    Future<void> runClean(WidgetTester tester, Future<void> Function() body) async {
      try {
        await body();
      } finally {
        debugDefaultTargetPlatformOverride = null;
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(nvDisplayCornersChannel, null);
        await tester.pumpWidget(const SizedBox.shrink());
        if (!c.isDisposed) {
          c.dispose();
          await tester.pump(const Duration(milliseconds: 1));
        }
      }
    }

    testWidgets('masks explicit displayCornerRadii by surface position and updates when moved', (tester) async {
      await runClean(tester, () async {
      const window = Size(400, 800);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      const raw = NvDisplayCornerRadiiData(
        topLeft: 55,
        topRight: 55,
        bottomRight: 48,
        bottomLeft: 48,
        continuous: true,
      );
      final offset = ValueNotifier<Offset>(Offset.zero);
      final surfaceSize = ValueNotifier<Size>(window);
      addTearDown(offset.dispose);
      addTearDown(surfaceSize.dispose);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(size: window, devicePixelRatio: 1.0),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: AnimatedBuilder(
                animation: Listenable.merge([offset, surfaceSize]),
                builder: (_, __) => Transform.translate(
                  offset: offset.value,
                  child: SizedBox.fromSize(
                    size: surfaceSize.value,
                    child: NvCanvasView(controller: c, displayCornerRadii: raw),
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(c.reportedDisplayCorners, raw, reason: 'full-screen surface receives all four corners');

      // Top-half split: keeps tl/tr, masks br/bl to 0.
      surfaceSize.value = const Size(400, 400);
      await tester.pump();
      await settle(tester, c);
      expect(
        c.reportedDisplayCorners,
        const NvDisplayCornerRadiiData(topLeft: 55, topRight: 55, bottomRight: 0, bottomLeft: 0, continuous: true),
      );

      // Translate down to bottom half: masks tl/tr to 0, restores br/bl.
      offset.value = const Offset(0, 400);
      await tester.pump();
      await settle(tester, c);
      expect(
        c.reportedDisplayCorners,
        const NvDisplayCornerRadiiData(topLeft: 0, topRight: 0, bottomRight: 48, bottomLeft: 48, continuous: true),
      );

      // Embedded card inset from all edges: masks to zero.
      offset.value = const Offset(20, 100);
      surfaceSize.value = const Size(360, 500);
      await tester.pump();
      await settle(tester, c);
      expect(c.reportedDisplayCorners, NvDisplayCornerRadiiData.zero);

      // Updating explicit `displayCornerRadii` widget prop re-publishes immediately.
      const updated = NvDisplayCornerRadiiData.uniform(36.0, continuous: false);
      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(size: window, devicePixelRatio: 1.0),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox.fromSize(
                size: window,
                child: NvCanvasView(controller: c, displayCornerRadii: updated),
              ),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(c.reportedDisplayCorners, updated);
      });
    });

    testWidgets('infers iOS Dynamic Island corners automatically when no override or plugin is set', (tester) async {
      await runClean(tester, () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      const window = Size(393, 852);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      tester.view.display.size = window;
      addTearDown(() {
        tester.view.reset();
        tester.view.display.reset();
      });

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(
            size: window,
            devicePixelRatio: 3.0,
            viewPadding: EdgeInsets.only(top: 59, bottom: 34),
          ),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(
        c.reportedDisplayCorners,
        const NvDisplayCornerRadiiData.uniform(55.0, continuous: true),
      );
      });
    });

    testWidgets('accepts native MethodChannel display corners on Android and masks embedded surfaces', (tester) async {
      await runClean(tester, () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      var channelCalls = 0;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
        nvDisplayCornersChannel,
        (call) async {
          if (call.method == 'getDisplayCorners') {
            channelCalls++;
            return <String, Object?>{
              'topLeft': 44.0,
              'topRight': 44.0,
              'bottomRight': 32.0,
              'bottomLeft': 32.0,
              'continuous': false,
            };
          }
          return null;
        },
      );

      const window = Size(412, 915);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(size: window, devicePixelRatio: 2.0),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox(width: 412, height: 450, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(channelCalls, greaterThanOrEqualTo(1));
      expect(
        c.reportedDisplayCorners,
        const NvDisplayCornerRadiiData(topLeft: 44, topRight: 44, bottomRight: 0, bottomLeft: 0, continuous: false),
      );
      });
    });

    testWidgets('re-queries platform corners after concurrent didChangeMetrics and clears back to null', (tester) async {
      await runClean(tester, () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      final firstReply = Completer<Object?>();
      final secondReply = Completer<Object?>();
      final thirdReply = Completer<Object?>();
      var callCount = 0;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
        nvDisplayCornersChannel,
        (call) {
          if (call.method != 'getDisplayCorners') return Future<Object?>.value(null);
          callCount++;
          if (callCount == 1) return firstReply.future;
          if (callCount == 2) return secondReply.future;
          return thirdReply.future;
        },
      );

      const window = Size(412, 915);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(size: window, devicePixelRatio: 2.0),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(callCount, 1);

      // Trigger didChangeMetrics while the first platform query is still in flight.
      tester.binding.handleMetricsChanged();
      await tester.pump();
      expect(callCount, 1, reason: 'second query coalesces while first is in flight');

      // Completing the first query immediately triggers the queued re-query.
      firstReply.complete(<String, Object?>{
        'topLeft': 44.0,
        'topRight': 44.0,
        'bottomRight': 44.0,
        'bottomLeft': 44.0,
        'continuous': false,
      });
      await tester.pump();
      await settle(tester, c);
      expect(callCount, 2, reason: 'queued re-query fires immediately when first completes');
      expect(c.reportedDisplayCorners, const NvDisplayCornerRadiiData.uniform(44.0, continuous: false));

      secondReply.complete(<String, Object?>{
        'topLeft': 28.0,
        'topRight': 28.0,
        'bottomRight': 28.0,
        'bottomLeft': 28.0,
        'continuous': false,
      });
      await tester.pump();
      await settle(tester, c);
      expect(c.reportedDisplayCorners, const NvDisplayCornerRadiiData.uniform(28.0, continuous: false));

      // Returning null (e.g. entering a floating window) clears stale corners back to fallback ZERO.
      tester.binding.handleMetricsChanged();
      await tester.pump();
      expect(callCount, 3);
      thirdReply.complete(null);
      await tester.pump();
      await settle(tester, c);
      expect(c.reportedDisplayCorners, NvDisplayCornerRadiiData.zero);
      });
    });

    testWidgets('uses physical display size in iPad Split View so narrow panes are not misclassified as iPhones',
        (tester) async {
      await runClean(tester, () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      const pane = Size(375, 1194);
      tester.view.physicalSize = const Size(750, 2388);
      tester.view.devicePixelRatio = 2.0;
      tester.view.display.size = const Size(1668, 2388); // iPad Pro 11" (834x1194 logical)
      tester.view.display.devicePixelRatio = 2.0;
      addTearDown(() {
        tester.view.reset();
        tester.view.display.reset();
      });

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(
            size: pane,
            devicePixelRatio: 2.0,
            viewPadding: EdgeInsets.only(top: 24, bottom: 20),
          ),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox.fromSize(size: pane, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(c.reportedDisplayCorners, const NvDisplayCornerRadiiData.uniform(18.0, continuous: true));
      });
    });

    testWidgets('desktop fallback emits zero corners when no native channel is registered', (tester) async {
      await runClean(tester, () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
      const window = Size(1280, 800);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(size: window, devicePixelRatio: 2.0),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: c)),
            ),
          ),
        ),
      );
      await settle(tester, c);
      expect(c.reportedDisplayCorners, NvDisplayCornerRadiiData.zero);
      });
    });

    testWidgets('renders live Kitchen Sink RoundedDrawerStage with iPhone 62pt corners and opens floating drawers',
        (tester) async {
      await runClean(tester, () async {
        final key = GlobalKey();
        const phone = Size(402, 874);
        tester.view.physicalSize = phone;
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        const iphoneCorners = NvDisplayCornerRadiiData.uniform(62.0, continuous: true);
        await tester.pumpWidget(
          MediaQuery(
            data: const MediaQueryData(
              size: phone,
              devicePixelRatio: 1.0,
              viewPadding: EdgeInsets.only(top: 62, bottom: 34),
            ),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: RepaintBoundary(
                  key: key,
                  child: SizedBox.fromSize(
                    size: phone,
                    child: NvCanvasView(controller: c, displayCornerRadii: iphoneCorners),
                  ),
                ),
              ),
            ),
          ),
        );
        await settle(tester, c);
        expect(c.reportedDisplayCorners, iphoneCorners);
        expect(c.setProps({'section': 'overlays'}), isTrue);
        await _settleRealTime(tester, c, ms: 250);
        await _saveShot(tester, key, 'flutter-rounded-drawer-stage-closed');

        // Open floating concentric Bottom Drawer and verify sheet + pinned Done footer mount.
        await _press(tester, c, 'ks-rounded-drawer-bottom');
        await _settleRealTime(tester, c, ms: 650);
        expect(c.withTree((t) => _slotByTestId(t, 'ks-rounded-drawer-sheet') != 0), isTrue);
        expect(c.withTree((t) => _slotByTestId(t, 'ks-rounded-drawer-done') != 0), isTrue);
        await _saveShot(tester, key, 'flutter-rounded-drawer-bottom-open');

        // Dismiss via pinned Done footer button.
        await _press(tester, c, 'ks-rounded-drawer-done');
        await _settleRealTime(tester, c, ms: 650);
        expect(c.withTree((t) => _slotByTestId(t, 'ks-rounded-drawer-sheet') == 0), isTrue);

        // Open Liquid Glass floating concentric Drawer.
        await _press(tester, c, 'ks-rounded-drawer-glass');
        await _settleRealTime(tester, c, ms: 650);
        expect(c.withTree((t) => _slotByTestId(t, 'ks-rounded-drawer-sheet') != 0), isTrue);
        await _saveShot(tester, key, 'flutter-rounded-drawer-glass-open');

        await _press(tester, c, 'ks-rounded-drawer-close');
        await _settleRealTime(tester, c, ms: 650);
      });
    });
  });
}
