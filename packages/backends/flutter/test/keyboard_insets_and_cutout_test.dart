// Unit & widget tests for Flutter soft keyboard insets (`NV_EVENT_WINDOW_KEYBOARD_INSETS`)
// and iOS landscape display-cutout side resolution (`NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT`).
import 'dart:async' show Completer;
import 'dart:typed_data';

import 'package:flutter/foundation.dart'
    show ChangeNotifier, TargetPlatform, ValueListenable, ValueNotifier, debugDefaultTargetPlatformOverride;
import 'package:flutter/material.dart' show MaterialApp, Scaffold;
import 'package:flutter/services.dart' show PlatformException;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final class _RecordedEvent {
  _RecordedEvent(this.serviceId, this.eventId, this.bufferRef, this.bytes);
  final int serviceId;
  final int eventId;
  final Uint8List bufferRef;
  final Uint8List bytes;
}

final class _MetricsFakeController extends ChangeNotifier implements NvCanvasController {
  _MetricsFakeController(this._scene) {
    attachHostEventSinkForTesting((serviceId, eventId, payload) {
      events.add(_RecordedEvent(serviceId, eventId, payload, Uint8List.fromList(payload)));
    });
  }

  final SceneReader _scene;
  final List<_RecordedEvent> events = <_RecordedEvent>[];
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final ValueNotifier<int> _scheme = ValueNotifier<int>(0);
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  bool _disposed = false;

  List<_RecordedEvent> get keyboardEvents => events
      .where((e) => e.serviceId == nvServiceWindow && e.eventId == nvEventWindowKeyboardInsets)
      .toList(growable: false);

  List<_RecordedEvent> get cutoutEvents => events
      .where((e) => e.serviceId == nvServiceWindow && e.eventId == nvEventWindowDisplayCutoutReport)
      .toList(growable: false);

  List<_RecordedEvent> get safeAreaEvents => events
      .where((e) => e.serviceId == nvServiceWindow && e.eventId == nvEventWindowSafeAreaInsets)
      .toList(growable: false);

  @override bool get isDisposed => _disposed;
  @override bool get isAbsorbingFrame => false;
  @override bool get isPairConnected => false;
  @override bool get dispatchIsSynchronous => true;
  @override ValueListenable<int> get focusedNode => _focused;
  @override int get focusedNodeId => _focused.value;
  @override String? get defaultFontFamily => null;
  @override NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  ValueListenable<int> get colorScheme => _scheme;
  @override T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override void dispatch(List<RuntimeEvent> events) {}
  @override void setViewport(Size size, double devicePixelRatio) {}
  @override void setGestureSettings({required double touchSlop}) {}
  @override void setReducedMotion(bool reduced) {}
  @override void dispose() {
    _disposed = true;
    _focused.dispose();
    _scheme.dispose();
    interceptsBack.dispose();
    super.dispose();
  }
  @override dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

SceneReader _emptyScene() {
  final b = SceneBuilder();
  b.node(const Rect.fromLTWH(0, 0, 400, 800));
  return b.build();
}

({double height, int durationMs, int flags}) _decodeKeyboard(Uint8List bytes) {
  expect(bytes.length, nvWindowKeyboardInsetsBytes);
  final bd = ByteData.sublistView(bytes);
  return (
    height: bd.getFloat32(NvKeyboardInsetsLayout.height, Endian.little),
    durationMs: bd.getUint16(NvKeyboardInsetsLayout.animationDurationMs, Endian.little),
    flags: bd.getUint16(NvKeyboardInsetsLayout.flags, Endian.little),
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('parsePlatformLandscapeCutoutEdge & queryPlatformLandscapeCutoutEdge', () {
    tearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(nvDisplayCutoutChannel, null);
    });

    test('parses canonical edges, UIKit interface orientations, ints, and rejects invalid values', () {
      expect(parsePlatformLandscapeCutoutEdge('left'), NvDisplayCutoutEdge.left);
      expect(parsePlatformLandscapeCutoutEdge('right'), NvDisplayCutoutEdge.right);
      expect(parsePlatformLandscapeCutoutEdge('none'), NvDisplayCutoutEdge.none);
      // UIKit UIInterfaceOrientation names the home-button side, opposite the sensor housing.
      expect(parsePlatformLandscapeCutoutEdge('landscapeRight'), NvDisplayCutoutEdge.left);
      expect(parsePlatformLandscapeCutoutEdge('landscapeLeft'), NvDisplayCutoutEdge.right);
      expect(parsePlatformLandscapeCutoutEdge('portrait'), NvDisplayCutoutEdge.none);
      expect(parsePlatformLandscapeCutoutEdge('portraitUpsideDown'), NvDisplayCutoutEdge.none);
      expect(parsePlatformLandscapeCutoutEdge('unknown'), NvDisplayCutoutEdge.none);
      expect(parsePlatformLandscapeCutoutEdge(NvDisplayCutoutEdge.left.code), NvDisplayCutoutEdge.left);
      expect(parsePlatformLandscapeCutoutEdge(NvDisplayCutoutEdge.right.code), NvDisplayCutoutEdge.right);
      expect(parsePlatformLandscapeCutoutEdge(null), isNull);
      expect(parsePlatformLandscapeCutoutEdge('invalid'), isNull);
      expect(parsePlatformLandscapeCutoutEdge(99), isNull);
    });

    test('queryPlatformLandscapeCutoutEdge handles replies, PlatformException, and MissingPluginException', () async {
      // Unregistered channel -> unsupported: true (latched by caller).
      final missing = await queryPlatformLandscapeCutoutEdge();
      expect(missing.edge, isNull);
      expect(missing.unsupported, isTrue);

      Object? nextReply = 'right';
      var throwPlatformError = false;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
        nvDisplayCutoutChannel,
        (call) async {
          expect(call.method, 'getLandscapeCutoutEdge');
          if (throwPlatformError) throw PlatformException(code: 'ERR');
          return nextReply;
        },
      );

      final right = await queryPlatformLandscapeCutoutEdge();
      expect(right.edge, NvDisplayCutoutEdge.right);
      expect(right.unsupported, isFalse);

      nextReply = 'left';
      final left = await queryPlatformLandscapeCutoutEdge();
      expect(left.edge, NvDisplayCutoutEdge.left);
      expect(left.unsupported, isFalse);

      throwPlatformError = true;
      final transient = await queryPlatformLandscapeCutoutEdge();
      expect(transient.edge, isNull);
      expect(transient.unsupported, isFalse);
    });
  });

  group('NvCanvasView soft keyboard insets (NV_EVENT_WINDOW_KEYBOARD_INSETS)', () {
    late _MetricsFakeController controller;

    setUp(() => controller = _MetricsFakeController(_emptyScene()));

    tearDown(() {
      debugDefaultTargetPlatformOverride = null;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(nvDisplayCutoutChannel, null);
      if (!controller.isDisposed) controller.dispose();
    });

    testWidgets('fires on mount, appearance, animation/resize, dismissal, dedups identical frames, and reuses 8B buffer',
        (tester) async {
      const window = Size(390, 844);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final insets = ValueNotifier<EdgeInsets>(EdgeInsets.zero);
      addTearDown(insets.dispose);

      await tester.pumpWidget(
        ValueListenableBuilder<EdgeInsets>(
          valueListenable: insets,
          builder: (_, viewInsets, __) => MediaQuery(
            data: MediaQueryData(
              size: window,
              devicePixelRatio: 1.0,
              viewPadding: const EdgeInsets.only(top: 59, bottom: 34),
              viewInsets: viewInsets,
            ),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: controller)),
              ),
            ),
          ),
        ),
      );
      await tester.pump();

      // Mount pushes initial hidden keyboard insets (0.0, flags=0).
      expect(controller.keyboardEvents.length, 1);
      final initial = _decodeKeyboard(controller.keyboardEvents.last.bytes);
      expect(initial.height, 0.0);
      expect(initial.flags, 0);
      expect(controller.reportedKeyboardInsets, (height: 0.0, flags: 0));
      final cutoutCountAfterMount = controller.cutoutEvents.length;

      // Duplicate metrics notification with unchanged insets must NOT push again.
      tester.binding.handleMetricsChanged();
      await tester.pump();
      expect(controller.keyboardEvents.length, 1, reason: 'duplicate frames must be deduped');

      // Keyboard animates open: 120 -> 336 (full height).
      insets.value = const EdgeInsets.only(bottom: 120);
      await tester.pump();
      expect(controller.keyboardEvents.length, 2);
      final midOpen = _decodeKeyboard(controller.keyboardEvents.last.bytes);
      expect(midOpen.height, closeTo(120.0, 1e-4));
      expect(midOpen.flags, nvKeyboardInsetFlagVisible);

      insets.value = const EdgeInsets.only(bottom: 336);
      await tester.pump();
      expect(controller.keyboardEvents.length, 3);
      final open = _decodeKeyboard(controller.keyboardEvents.last.bytes);
      expect(open.height, closeTo(336.0, 1e-4));
      expect(open.flags, nvKeyboardInsetFlagVisible);

      // Identical frame while keyboard is open must dedup (0 extra pushes).
      tester.binding.handleMetricsChanged();
      await tester.pump();
      expect(controller.keyboardEvents.length, 3);

      // Keyboard resizes (e.g. suggestion bar / emoji picker): 336 -> 290.
      insets.value = const EdgeInsets.only(bottom: 290);
      await tester.pump();
      expect(controller.keyboardEvents.length, 4);
      expect(_decodeKeyboard(controller.keyboardEvents.last.bytes).height, closeTo(290.0, 1e-4));

      // Keyboard dismisses: 290 -> 0 clears VISIBLE flag.
      insets.value = EdgeInsets.zero;
      await tester.pump();
      expect(controller.keyboardEvents.length, 5);
      final dismissed = _decodeKeyboard(controller.keyboardEvents.last.bytes);
      expect(dismissed.height, 0.0);
      expect(dismissed.flags, 0);

      // Zero steady-state allocations: every keyboard push reused the exact same 8-byte buffer,
      // and keyboard-only animation frames never re-encoded or re-pushed display cutout reports.
      final firstBuf = controller.keyboardEvents.first.bufferRef;
      for (final ev in controller.keyboardEvents) {
        expect(identical(ev.bufferRef, firstBuf), isTrue, reason: 'must reuse pre-allocated 8B keyboard buffer');
      }
      expect(controller.cutoutEvents.length, cutoutCountAfterMount);
    });

    testWidgets('clamps keyboard occlusion to the surface rect in split-screen / embedded layouts', (tester) async {
      const window = Size(390, 844);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final surfaceRect = ValueNotifier<Rect>(const Rect.fromLTWH(0, 0, 390, 400));
      addTearDown(surfaceRect.dispose);

      await tester.pumpWidget(
        ValueListenableBuilder<Rect>(
          valueListenable: surfaceRect,
          builder: (_, rect, __) => MediaQuery(
            data: const MediaQueryData(
              size: window,
              devicePixelRatio: 1.0,
              viewInsets: EdgeInsets.only(bottom: 336),
            ),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: Transform.translate(
                  offset: rect.topLeft,
                  child: SizedBox(width: rect.width, height: rect.height, child: NvCanvasView(controller: controller)),
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pump();
      await tester.pump();

      // Top-half split-screen surface ends at y=400 (444pt above bottom) -> 0 occlusion from 336pt keyboard!
      expect(controller.reportedKeyboardInsets, (height: 0.0, flags: 0));

      // Surface extending to y=600 (244pt above bottom) -> exact 336 - 244 = 92pt occlusion!
      surfaceRect.value = const Rect.fromLTWH(0, 0, 390, 600);
      await tester.pump();
      await tester.pump();
      expect(controller.reportedKeyboardInsets, (height: 92.0, flags: nvKeyboardInsetFlagVisible));

      // Surface translated to bottom half (y=444..844) -> full 336pt occlusion!
      surfaceRect.value = const Rect.fromLTWH(0, 444, 390, 400);
      await tester.pump();
      await tester.pump();
      expect(controller.reportedKeyboardInsets, (height: 336.0, flags: nvKeyboardInsetFlagVisible));
    });

    testWidgets('initial mount of unoccluded top-half split-screen surface emits zero VISIBLE events even on frame 1',
        (tester) async {
      const window = Size(390, 844);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(
            size: window,
            devicePixelRatio: 1.0,
            viewInsets: EdgeInsets.only(bottom: 336),
          ),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.topLeft,
              child: SizedBox(width: 390, height: 400, child: NvCanvasView(controller: controller)),
            ),
          ),
        ),
      );
      await tester.pump();

      expect(controller.keyboardEvents.length, 1);
      final ev = _decodeKeyboard(controller.keyboardEvents.single.bytes);
      expect(ev.height, 0.0);
      expect(ev.flags, 0, reason: 'must never emit a frame-0 VISIBLE spike before layout');
    });

    testWidgets('clamps short bottom-anchored embedded surface occlusion to surface.height', (tester) async {
      const window = Size(390, 844);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(
            size: window,
            devicePixelRatio: 1.0,
            viewInsets: EdgeInsets.only(bottom: 300),
          ),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: Align(
              alignment: Alignment.bottomLeft,
              child: SizedBox(width: 390, height: 120, child: NvCanvasView(controller: controller)),
            ),
          ),
        ),
      );
      await tester.pump();

      expect(controller.reportedKeyboardInsets, (height: 120.0, flags: nvKeyboardInsetFlagVisible));
    });

    testWidgets('Scaffold(resizeToAvoidBottomInset: true) avoids 1-frame overlay spike and 34pt dead gap',
        (tester) async {
      const window = Size(390, 844);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      tester.view.viewPadding = const FakeViewPadding(top: 59, bottom: 34);
      tester.view.padding = const FakeViewPadding(top: 59, bottom: 34);
      tester.view.viewInsets = FakeViewPadding.zero;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            resizeToAvoidBottomInset: true,
            body: NvCanvasView(controller: controller),
          ),
        ),
      );
      await tester.pump();
      expect(controller.reportedKeyboardInsets, (height: 0.0, flags: 0));
      final closedSafeBottom = ByteData.sublistView(controller.safeAreaEvents.last.bytes)
          .getFloat32(NvSafeAreaInsetsLayout.bottom, Endian.little);
      expect(closedSafeBottom, closeTo(34.0, 1e-4));

      // Open 336pt keyboard: Scaffold shrinks body to 508pt & strips viewInsets.bottom -> zero 1-frame
      // overlay spike, OS_ADJUSTS_RESIZE flag set, and safeBottom drops to 0 (no 34pt dead gap).
      controller.events.clear();
      tester.view.viewInsets = const FakeViewPadding(bottom: 336);
      tester.view.padding = const FakeViewPadding(top: 59, bottom: 0);
      await tester.pump();

      expect(controller.keyboardEvents.length, 1, reason: 'must not emit a stale pre-layout overlay frame first');
      final openEv = _decodeKeyboard(controller.keyboardEvents.single.bytes);
      expect(openEv.height, closeTo(336.0, 1e-4));
      expect(openEv.flags, nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagOsAdjustsResize);
      final openSafeBottom = ByteData.sublistView(controller.safeAreaEvents.last.bytes)
          .getFloat32(NvSafeAreaInsetsLayout.bottom, Endian.little);
      expect(openSafeBottom, closeTo(0.0, 1e-4));

      // Dismiss keyboard: restores hidden keyboard + 34pt home-indicator safe area.
      tester.view.viewInsets = FakeViewPadding.zero;
      tester.view.padding = const FakeViewPadding(top: 59, bottom: 34);
      await tester.pump();
      expect(controller.reportedKeyboardInsets, (height: 0.0, flags: 0));
      final restoredSafeBottom = ByteData.sublistView(controller.safeAreaEvents.last.bytes)
          .getFloat32(NvSafeAreaInsetsLayout.bottom, Endian.little);
      expect(restoredSafeBottom, closeTo(34.0, 1e-4));
    });

    test('reportKeyboardInsets masks flags to 0x7 and includes animationDurationMs in dedup', () {
      controller.reportKeyboardInsets(height: 280, animationDurationMs: 250, flags: 0xFFFF);
      expect(controller.keyboardEvents.length, 1);
      final first = _decodeKeyboard(controller.keyboardEvents.last.bytes);
      expect(first.height, closeTo(280.0, 1e-4));
      expect(first.durationMs, 250);
      expect(first.flags, nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss | nvKeyboardInsetFlagOsAdjustsResize);

      // Identical (height, durationMs, flags) dedups.
      controller.reportKeyboardInsets(height: 280, animationDurationMs: 250, flags: 0xFFFF);
      expect(controller.keyboardEvents.length, 1);

      // Different animationDurationMs emits cleanly.
      controller.reportKeyboardInsets(height: 280, animationDurationMs: 0, flags: nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss | nvKeyboardInsetFlagOsAdjustsResize);
      expect(controller.keyboardEvents.length, 2);
      expect(_decodeKeyboard(controller.keyboardEvents.last.bytes).durationMs, 0);
    });
  });

  group('NvCanvasView iOS landscape cutout edge', () {
    late _MetricsFakeController controller;

    setUp(() => controller = _MetricsFakeController(_emptyScene()));

    tearDown(() {
      debugDefaultTargetPlatformOverride = null;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(nvDisplayCutoutChannel, null);
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(nvDisplayCornersChannel, null);
      if (!controller.isDisposed) controller.dispose();
    });

    testWidgets('injects landscape left/right sensor edges (UIKit landscapeRight->left, landscapeLeft->right) and portrait on iOS',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      try {
        const landscape = Size(852, 393);
        const portrait = Size(393, 852);
        tester.view.physicalSize = landscape;
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        Future<void> pumpScene(Size size, EdgeInsets viewPadding, NvDisplayCutoutEdge? edge) async {
          tester.view.physicalSize = size;
          await tester.pumpWidget(
            MediaQuery(
              data: MediaQueryData(size: size, devicePixelRatio: 3.0, viewPadding: viewPadding),
              child: Directionality(
                textDirection: TextDirection.ltr,
                child: Align(
                  alignment: Alignment.topLeft,
                  child: SizedBox.fromSize(
                    size: size,
                    child: NvCanvasView(controller: controller, displayCutoutLandscapeEdge: edge),
                  ),
                ),
              ),
            ),
          );
          await tester.pump();
          await tester.pump();
        }

        // Landscape with sensors on left: equal left/right insets, landscapeEdge == left.
        await pumpScene(landscape, const EdgeInsets.only(left: 59, right: 59, bottom: 21), NvDisplayCutoutEdge.left);
        final leftReport = controller.reportedDisplayCutoutReport!;
        expect(leftReport.length, NvDisplayCutoutReportLayout.size);
        expect(leftReport[NvDisplayCutoutReportLayout.source], NvDisplayCutoutSource.iphone.code);
        expect(leftReport[NvDisplayCutoutReportLayout.landscapeEdge], NvDisplayCutoutEdge.left.code);

        // Landscape with sensors on right: equal left/right insets, landscapeEdge == right.
        await pumpScene(landscape, const EdgeInsets.only(left: 59, right: 59, bottom: 21), NvDisplayCutoutEdge.right);
        final rightReport = controller.reportedDisplayCutoutReport!;
        expect(rightReport[NvDisplayCutoutReportLayout.source], NvDisplayCutoutSource.iphone.code);
        expect(rightReport[NvDisplayCutoutReportLayout.landscapeEdge], NvDisplayCutoutEdge.right.code);

        // Portrait: top inset = 59, landscapeEdge == none.
        await pumpScene(portrait, const EdgeInsets.only(top: 59, bottom: 34), NvDisplayCutoutEdge.none);
        final portraitReport = controller.reportedDisplayCutoutReport!;
        expect(portraitReport[NvDisplayCutoutReportLayout.source], NvDisplayCutoutSource.iphone.code);
        expect(portraitReport[NvDisplayCutoutReportLayout.landscapeEdge], NvDisplayCutoutEdge.none.code);
        expect(
          ByteData.sublistView(portraitReport).getFloat32(NvDisplayCutoutReportLayout.safeTop, Endian.little),
          closeTo(59.0, 1e-4),
        );
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets('queries nvDisplayCutoutChannel on iOS and coalesces rotation re-queries; skips non-iOS',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      try {
        const landscape = Size(852, 393);
        tester.view.physicalSize = landscape;
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        final firstReply = Completer<Object?>();
        final secondReply = Completer<Object?>();
        var calls = 0;
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
          nvDisplayCutoutChannel,
          (call) {
            if (call.method != 'getLandscapeCutoutEdge') return Future<Object?>.value(null);
            calls++;
            return calls == 1 ? firstReply.future : secondReply.future;
          },
        );

        await tester.pumpWidget(
          MediaQuery(
            data: const MediaQueryData(
              size: landscape,
              devicePixelRatio: 3.0,
              viewPadding: EdgeInsets.only(left: 59, right: 59, bottom: 21),
            ),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: SizedBox.fromSize(size: landscape, child: NvCanvasView(controller: controller)),
              ),
            ),
          ),
        );
        await tester.pump();
        expect(calls, 1);

        // Rotation triggers didChangeMetrics while first query is still in flight -> coalesced.
        tester.binding.handleMetricsChanged();
        await tester.pump();
        expect(calls, 1);

        // First reply reports sensors on right -> updates cutout report and fires queued re-query.
        firstReply.complete('right');
        await tester.pump();
        await tester.pump();
        expect(calls, 2);
        expect(controller.reportedDisplayCutoutReport![NvDisplayCutoutReportLayout.landscapeEdge],
            NvDisplayCutoutEdge.right.code);

        // Second reply reports sensors on left -> updates cutout report.
        secondReply.complete('left');
        await tester.pump();
        await tester.pump();
        expect(controller.reportedDisplayCutoutReport![NvDisplayCutoutReportLayout.landscapeEdge],
            NvDisplayCutoutEdge.left.code);

        // Non-iOS platforms never invoke the iOS cutout orientation channel.
        await tester.pumpWidget(const SizedBox.shrink());
        debugDefaultTargetPlatformOverride = TargetPlatform.android;
        final callsBeforeAndroid = calls;
        await tester.pumpWidget(
          MediaQuery(
            data: const MediaQueryData(size: landscape, devicePixelRatio: 2.0),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: SizedBox.fromSize(size: landscape, child: NvCanvasView(controller: controller)),
              ),
            ),
          ),
        );
        await tester.pump();
        expect(calls, callsBeforeAndroid, reason: 'Android must not probe iOS cutout channel');
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets('keyboard-only viewInsets animation frames emit zero MethodChannel IPC; viewport geometry change re-queries',
        (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      try {
        const portrait = Size(393, 852);
        const landscape = Size(852, 393);
        tester.view.physicalSize = portrait;
        tester.view.devicePixelRatio = 1.0;
        tester.view.viewPadding = const FakeViewPadding(top: 59, bottom: 34);
        tester.view.viewInsets = FakeViewPadding.zero;
        addTearDown(tester.view.reset);

        var cutoutCalls = 0;
        var cornerCalls = 0;
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
          nvDisplayCutoutChannel,
          (call) async {
            if (call.method == 'getLandscapeCutoutEdge') cutoutCalls++;
            return 'none';
          },
        );
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
          nvDisplayCornersChannel,
          (call) async {
            if (call.method == 'getDisplayCorners') cornerCalls++;
            return <String, Object?>{'topLeft': 55.0, 'topRight': 55.0, 'bottomRight': 55.0, 'bottomLeft': 55.0, 'continuous': true};
          },
        );

        await tester.pumpWidget(
          Directionality(
            textDirection: TextDirection.ltr,
            child: MediaQuery.fromView(
              view: tester.view,
              child: NvCanvasView(controller: controller),
            ),
          ),
        );
        await tester.pump();
        expect(cutoutCalls, 1);
        expect(cornerCalls, 1);

        // Simulate 10 consecutive 120Hz keyboard animation frames changing ONLY viewInsets.bottom.
        for (final kb in const <double>[40, 90, 150, 220, 290, 336, 260, 170, 80, 0]) {
          tester.view.viewInsets = FakeViewPadding(bottom: kb);
          await tester.pump();
        }
        expect(cutoutCalls, 1, reason: 'keyboard animation frames must make ZERO getLandscapeCutoutEdge IPC calls');
        expect(cornerCalls, 1, reason: 'keyboard animation frames must make ZERO getDisplayCorners IPC calls');

        // Rotating viewport size MUST re-query both platform channels exactly once (no double query).
        tester.view.physicalSize = landscape;
        await tester.pump();
        expect(cutoutCalls, 2, reason: 'orientation/viewport change must re-query getLandscapeCutoutEdge once');
        expect(cornerCalls, 2, reason: 'orientation/viewport change must re-query getDisplayCorners once');

        // Updating viewPadding also re-queries both platform channels once.
        tester.view.viewPadding = const FakeViewPadding(left: 59, right: 59, bottom: 21);
        await tester.pump();
        expect(cutoutCalls, 3, reason: 'viewPadding change must re-query getLandscapeCutoutEdge once');
        expect(cornerCalls, 3, reason: 'viewPadding change must re-query getDisplayCorners once');

        // A non-geometry handleMetricsChanged() tick must not leave _platformQueriedThisFrame stale
        // so a later scoped MediaQuery geometry change still triggers platform re-queries.
        final scopedSize = ValueNotifier<Size>(landscape);
        addTearDown(scopedSize.dispose);
        await tester.pumpWidget(
          Directionality(
            textDirection: TextDirection.ltr,
            child: ValueListenableBuilder<Size>(
              valueListenable: scopedSize,
              builder: (_, sz, __) => MediaQuery(
                data: MediaQueryData(size: sz, devicePixelRatio: 1.0),
                child: SizedBox.fromSize(size: sz, child: NvCanvasView(controller: controller)),
              ),
            ),
          ),
        );
        await tester.pump();
        final callsBeforeTick = cutoutCalls;
        tester.binding.handleMetricsChanged();
        await tester.pump();
        expect(cutoutCalls, callsBeforeTick + 1);
        scopedSize.value = const Size(393, 852);
        await tester.pump();
        expect(cutoutCalls, callsBeforeTick + 2, reason: 'later scoped MediaQuery size change must re-query');
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  });

  group('Flutter KeyboardMode focused-node scroll reveal', () {
    test('resolveKeyboardRevealLimit and computeKeyboardRevealDelta match core ABI semantics', () {
      expect(resolveKeyboardRevealLimit(800, 300, visible: true, osAdjustsResize: false),
          closeTo(800.0 - 300.0 - nvKeyboardRevealMarginPx, 1e-4));
      expect(resolveKeyboardRevealLimit(500, 300, visible: true, osAdjustsResize: true),
          closeTo(500.0 - nvKeyboardRevealMarginPx, 1e-4));
      expect(resolveKeyboardRevealLimit(800, 300, visible: false, osAdjustsResize: false), isNull);
      expect(resolveKeyboardRevealLimit(200, 300, visible: true, osAdjustsResize: false), 0.0);
      expect(resolveKeyboardRevealLimit(double.nan, 300, visible: true, osAdjustsResize: false), isNull);

      expect(computeKeyboardRevealDelta(10, 50, 0, 100), 0.0);
      expect(computeKeyboardRevealDelta(90, 130, 0, 100), 30.0);
      expect(computeKeyboardRevealDelta(-40, -10, 0, 100), -40.0);
      expect(computeKeyboardRevealDelta(60, 300, 0, 100), 60.0);
      expect(computeKeyboardRevealDelta(double.nan, 10, 0, 100), 0.0);
    });

    testWidgets('scrolls focused node on show, resize, rapid focus switch, clamps to maxY, and restores on dismiss',
        (tester) async {
      const window = Size(400, 800);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var scrollY = 0.0;
      late int scrollerId;
      late int fieldA;
      late int fieldB;
      SceneReader buildScene() {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 400, 800));
        final sc = b.node(const Rect.fromLTWH(0, 0, 400, 800), parent: root);
        b.bits(scrollShape, sc, ScrollTable.axes, NvScrollAxes.vertical);
        b.node(const Rect.fromLTWH(0, 0, 400, 1200), parent: sc); // content height = 1200 (maxY = 400)
        final a = b.node(const Rect.fromLTWH(20, 620, 360, 44), parent: sc); // bottom = 664
        final fB = b.node(const Rect.fromLTWH(20, 1080, 360, 44), parent: sc); // bottom = 1124 -> clamped to maxY=400
        b.scrollOffset(sc, 0, scrollY);
        final r = b.build();
        scrollerId = r.nodeId(sc);
        fieldA = r.nodeId(a);
        fieldB = r.nodeId(fB);
        return r;
      }

      var currentScene = buildScene();
      final ctrl = _RevealFakeController(
        () => currentScene,
        onScrollBy: (id, dx, dy) {
          expect(id, scrollerId);
          expect(dx, 0.0);
          scrollY = (scrollY + dy).clamp(0.0, 400.0);
          currentScene = buildScene();
          return (0.0, scrollY);
        },
      );
      addTearDown(ctrl.dispose);

      final insets = ValueNotifier<EdgeInsets>(EdgeInsets.zero);
      addTearDown(insets.dispose);

      await tester.pumpWidget(
        ValueListenableBuilder<EdgeInsets>(
          valueListenable: insets,
          builder: (_, viewInsets, __) => MediaQuery(
            data: MediaQueryData(size: window, devicePixelRatio: 1.0, viewInsets: viewInsets),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: ctrl)),
              ),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(scrollY, 0.0);

      // Focus fieldA (y=620..664), then open 300pt overlaying keyboard -> limit = 800 - 300 - 8 = 492 -> dy = 664 - 492 = 172.
      ctrl.setFocus(fieldA);
      await tester.pump();
      insets.value = const EdgeInsets.only(bottom: 300);
      await tester.pump();
      expect(scrollY, closeTo(172.0, 1e-3), reason: 'keyboard show reveals fieldA above keyboard + 8px margin');

      // Keyboard resizes taller (300 -> 360) -> limit = 432 -> fieldA bottom is 492 -> additional +60 -> scrollY = 232.
      insets.value = const EdgeInsets.only(bottom: 360);
      await tester.pump();
      expect(scrollY, closeTo(232.0, 1e-3), reason: 'keyboard resize grows reveal offset cleanly');

      // Rapid focus switch to fieldB (y=1080..1124) while keyboard is open -> clamped strictly to maxY = 400.
      ctrl.setFocus(fieldB);
      await tester.pump();
      expect(scrollY, closeTo(400.0, 1e-3), reason: 'rapid focus switch clamps to scroll maxY without over-scrolling');

      // Dismiss keyboard -> cleanly restores original pre-keyboard scrollY = 0.0!
      insets.value = EdgeInsets.zero;
      await tester.pump();
      expect(scrollY, closeTo(0.0, 1e-3), reason: 'keyboard dismiss restores original scroll offset');

      // Manual user scroll while keyboard is open is preserved on dismiss (no jarring snap-back).
      ctrl.setFocus(fieldA);
      insets.value = const EdgeInsets.only(bottom: 300);
      await tester.pump();
      expect(scrollY, closeTo(172.0, 1e-3));
      scrollY = 250.0;
      currentScene = buildScene();
      insets.value = EdgeInsets.zero;
      await tester.pump();
      expect(scrollY, closeTo(250.0, 1e-3), reason: 'manual scroll during open keyboard is respected on dismiss');
    });

    test('OS_ADJUSTS_RESIZE reveals focused field below resized surface limit and restores on dismiss', () {
      var scrollY = 0.0;
      late int scrollerId;
      late int fieldA;
      SceneReader buildScene() {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 400, 500)); // already resized above 300px IME
        final sc = b.node(const Rect.fromLTWH(0, 0, 400, 500), parent: root);
        b.bits(scrollShape, sc, ScrollTable.axes, NvScrollAxes.vertical);
        b.node(const Rect.fromLTWH(0, 0, 400, 1200), parent: sc);
        final a = b.node(const Rect.fromLTWH(20, 620, 360, 44), parent: sc); // bottom=664 > 500-8=492
        b.scrollOffset(sc, 0, scrollY);
        final r = b.build();
        scrollerId = r.nodeId(sc);
        fieldA = r.nodeId(a);
        return r;
      }

      var currentScene = buildScene();
      final ctrl = _RevealFakeController(
        () => currentScene,
        onScrollBy: (id, dx, dy) {
          expect(id, scrollerId);
          scrollY = (scrollY + dy).clamp(0.0, 700.0);
          currentScene = buildScene();
          return (0.0, scrollY);
        },
      );
      ctrl.setFocus(fieldA);
      ctrl.reportKeyboardInsets(
        height: 300.0,
        flags: nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagOsAdjustsResize,
        surfaceHeight: 500.0,
      );
      expect(scrollY, closeTo(172.0, 1e-3), reason: 'OS_ADJUSTS_RESIZE must reveal focused field below resized layout limit');
      ctrl.reportKeyboardInsets(height: 0.0, flags: 0, surfaceHeight: 800.0);
      expect(scrollY, closeTo(0.0, 1e-3), reason: 'dismiss after OS_ADJUSTS_RESIZE restores original scrollY');
      ctrl.dispose();
    });
  });
}

final class _RevealFakeController extends ChangeNotifier implements NvCanvasController {
  _RevealFakeController(
    this._readScene, {
    required (double, double)? Function(int scrollerId, double dx, double dy) onScrollBy,
  }) {
    attachHostEventSinkForTesting((_, __, ___) {}, scrollBy: onScrollBy);
  }

  final SceneReader Function() _readScene;
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final ValueNotifier<int> _scheme = ValueNotifier<int>(0);
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  bool _disposed = false;

  void setFocus(int nodeId) => _focused.value = nodeId;

  @override bool get isDisposed => _disposed;
  @override bool get isAbsorbingFrame => false;
  @override bool get isPairConnected => false;
  @override bool get dispatchIsSynchronous => true;
  @override ValueListenable<int> get focusedNode => _focused;
  @override int get focusedNodeId => _focused.value;
  @override String? get defaultFontFamily => null;
  @override NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  ValueListenable<int> get colorScheme => _scheme;
  @override T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_readScene()));
  @override void dispatch(List<RuntimeEvent> events) {}
  @override void setViewport(Size size, double devicePixelRatio) {}
  @override void setGestureSettings({required double touchSlop}) {}
  @override void setReducedMotion(bool reduced) {}
  @override void dispose() {
    _disposed = true;
    _focused.dispose();
    _scheme.dispose();
    interceptsBack.dispose();
    super.dispose();
  }
  @override dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
