import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_flutter/web.dart';
import 'package:video_showcase_flutter/main.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  const channel = MethodChannel(nvVideoFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
  });

  testWidgets('exercises full InMemory video lifecycle, controls, fit modes, and events', (
    tester,
  ) async {
    final controller = VideoShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(VideoShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.text('supported: yes'), findsOneWidget);
    expect(find.text('State: (no active session)'), findsOneWidget);

    // Create session -> Loading -> Ready with metadata.
    await _scrollAndTap(tester, find.byKey(const Key('btn-create-session')));
    expect(controller.sessionId, isNonZero);
    expect(find.text('State: Ready'), findsOneWidget);
    expect(find.text('Dimensions: 1920x1080'), findsOneWidget);

    // Play -> Seek 15s -> Mute -> Loop -> Playback rate presets -> Pause.
    await _scrollAndTap(tester, find.byKey(const Key('btn-play')));
    expect(find.text('State: Playing'), findsOneWidget);

    await _scrollAndTap(tester, find.byKey(const Key('btn-seek-15')));
    expect(controller.snapshot?.positionMs, VideoShowcaseController.demoSeekTargetMs);

    await _scrollAndTap(tester, find.byKey(const Key('switch-muted')));
    expect(controller.snapshot?.muted, isTrue);

    await _scrollAndTap(tester, find.byKey(const Key('switch-looping')));
    expect(controller.snapshot?.looping, isTrue);

    for (final rate in kSpeedOptions) {
      await _scrollAndTap(tester, find.byKey(Key('rate-$rate')));
      expect(controller.snapshot?.playbackRate, closeTo(rate, 1e-4));
    }

    // Resize mode selection.
    await _scrollAndTap(tester, find.byKey(const Key('fit-cover')));
    expect(controller.fitMode, NvVideoResizeMode.cover);
    expect(find.text('Fit: Cover (cover) • Controls: on'), findsOneWidget);

    await _scrollAndTap(tester, find.byKey(const Key('fit-fill')));
    expect(controller.fitMode, NvVideoResizeMode.fill);

    // Simulate progress, ended (looping keeps Playing), and error events.
    await _scrollAndTap(tester, find.byKey(const Key('btn-sim-progress')));
    await _scrollAndTap(tester, find.byKey(const Key('btn-sim-ended')));
    expect(controller.snapshot?.state, VideoPlaybackState.playing);
    expect(controller.snapshot?.positionMs, 0);

    await _scrollAndTap(tester, find.byKey(const Key('btn-sim-error')));
    expect(controller.snapshot?.state, VideoPlaybackState.failed);

    final eventKinds = controller.eventLog.map((e) => e.kind).toSet();
    expect(eventKinds, containsAll(<String>['ready', 'stateChanged', 'progress', 'ended', 'error']));

    // Recover with HLS preset, pause, and close session cleanly.
    await _scrollAndTap(tester, find.byKey(const Key('preset-hls')));
    expect(controller.snapshot?.state, VideoPlaybackState.ready);
    await _scrollAndTap(tester, find.byKey(const Key('btn-pause')));
    expect(controller.snapshot?.state, VideoPlaybackState.paused);

    await tester.tap(find.byKey(const Key('btn-close-session')));
    await tester.pumpAndSettle();
    expect(controller.sessionId, 0);
    expect(find.text('State: (no active session)'), findsOneWidget);
  });

  testWidgets('rejects invalid URIs, rates, and NaN volume without disturbing active session', (
    tester,
  ) async {
    final controller = VideoShowcaseController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(VideoShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    controller.createSession(kVideoSourcePresets.first.uri);
    controller.setVolume(0.5);
    controller.setPlaybackRate(1.5);
    await tester.pumpAndSettle();

    final originalSid = controller.sessionId;
    final originalSource = controller.activeSource;
    final expectedCode = 'Error (${ModStatus.invalidArg.code}):';

    for (final probe in VideoValidationProbe.values) {
      await _scrollAndTap(tester, find.byKey(Key(probe.keyName)));
      expect(controller.lastError, isNotNull, reason: 'Expected error for ${probe.name}');
      expect(
        controller.lastError,
        contains(expectedCode),
        reason: 'Expected invalidArg for ${probe.name}, got ${controller.lastError}',
      );
    }

    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(controller.sessionId, originalSid);
    expect(controller.activeSource, originalSource);
    expect(controller.snapshot?.volume, closeTo(0.5, 1e-4));
    expect(controller.snapshot?.playbackRate, closeTo(1.5, 1e-4));
  });

  testWidgets('exercises FlutterVideoChannelBackend over mocked MethodChannel including live onPositionUpdate and looping rate',
      (tester) async {
    final invokedCalls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      invokedCalls.add(call);
      if (call.method == 'capabilities') {
        return <String, Object?>{
          'supported': true,
          'supportsHardwareDecode': true,
          'supportsExternalTexture': false,
          'supportsRateControl': true,
          'supportsPip': false,
        };
      }
      return null;
    });

    final channelBackend = FlutterVideoChannelBackend(channel: channel);
    final controller = VideoShowcaseController(
      initialMode: VideoDriverMode.methodChannel,
      channelBackend: channelBackend,
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(VideoShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    await controller.queryCapabilities();
    await tester.pumpAndSettle();
    expect(controller.capabilities?.supported, isTrue);
    expect(controller.capabilities?.supportsHardwareDecode, isTrue);

    controller.createSession(kVideoSourcePresets.first.uri);
    await tester.pumpAndSettle();
    expect(invokedCalls.map((c) => c.method), containsAll(<String>['capabilities', 'createPlayer', 'loadSource']));

    // Simulate inbound native onPrepared callback over the channel.
    const codec = StandardMethodCodec();
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      nvVideoFlutterChannelName,
      codec.encodeMethodCall(
        MethodCall('onPrepared', <String, Object?>{
          'sessionId': controller.sessionId,
          'sourceGen': 0,
          'durationMs': 45000,
          'width': 1280,
          'height': 720,
        }),
      ),
      (_) {},
    );
    await tester.pumpAndSettle();

    expect(controller.snapshot?.state, VideoPlaybackState.ready);
    expect(controller.snapshot?.durationMs, 45000);
    expect(controller.snapshot?.videoWidth, 1280);

    // Live onPositionUpdate updates controller snapshot and refreshes rendered UI.
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      nvVideoFlutterChannelName,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': controller.sessionId,
          'positionMs': 12500,
          'durationMs': 45000,
        }),
      ),
      (_) {},
    );
    await tester.pumpAndSettle();
    expect(controller.snapshot?.positionMs, 12500);
    expect(find.textContaining('00:12.5 / 00:45.0'), findsOneWidget);

    controller.play();
    controller.seekMs(5000);
    controller.setPlaybackRate(1.5);
    controller.setLooping(true);
    invokedCalls.clear();

    // Looping completion must re-apply playbackRate (1.5x) after seekTo(0) + start().
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      nvVideoFlutterChannelName,
      codec.encodeMethodCall(
        MethodCall('onCompletion', <String, Object?>{
          'sessionId': controller.sessionId,
          'sourceGen': 0,
        }),
      ),
      (_) {},
    );
    await tester.pumpAndSettle();
    expect(controller.snapshot?.state, VideoPlaybackState.playing);
    expect(controller.snapshot?.positionMs, 0);
    expect(controller.snapshot?.playbackRate, closeTo(1.5, 1e-4));
    final loopMethods = invokedCalls.map((c) => c.method).toList();
    expect(loopMethods, containsAllInOrder(<String>['seekTo', 'start', 'setPlaybackRate']));
    final rateCall = invokedCalls.lastWhere((c) => c.method == 'setPlaybackRate');
    expect((rateCall.arguments as Map<Object?, Object?>)['rate'], closeTo(1.5, 1e-4));

    controller.closeSession();
    await tester.pumpAndSettle();
    expect(invokedCalls.map((c) => c.method), contains('releasePlayer'));
  });

  testWidgets('rapid switchDriverMode drops stale out-of-order MethodChannel capabilities responses', (
    tester,
  ) async {
    final pendingCaps = Completer<Map<String, Object?>?>();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) {
      if (call.method == 'capabilities') {
        return pendingCaps.future;
      }
      return Future<Object?>.value(null);
    });

    final controller = VideoShowcaseController(
      initialMode: VideoDriverMode.inMemory,
      channelBackend: FlutterVideoChannelBackend(channel: channel),
    );
    addTearDown(controller.dispose);

    var notifications = 0;
    controller.addListener(() => notifications++);

    // Switch to MethodChannel: must notify immediately before awaiting capabilities.
    final switchToChannel = controller.switchDriverMode(VideoDriverMode.methodChannel);
    expect(controller.driverMode, VideoDriverMode.methodChannel);
    expect(notifications, greaterThanOrEqualTo(1));

    // Rapidly switch back to InMemory while MethodChannel capabilities is still in flight.
    await controller.switchDriverMode(VideoDriverMode.inMemory);
    expect(controller.driverMode, VideoDriverMode.inMemory);
    expect(controller.capabilities?.supported, isTrue);

    // Now resolve the stale MethodChannel capabilities call with an error — must be ignored.
    pendingCaps.completeError(PlatformException(code: 'IO_ERR', message: 'stale channel failure'));
    await switchToChannel;

    expect(controller.driverMode, VideoDriverMode.inMemory);
    expect(controller.lastError, isNull);
    expect(controller.capabilities?.supported, isTrue);
  });

  testWidgets('VideoShowcaseApp didUpdateWidget swaps owned to external controller without clobbering channel handler', (
    tester,
  ) async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'capabilities') {
        return <String, Object?>{
          'supported': true,
          'supportsHardwareDecode': true,
          'supportsExternalTexture': false,
          'supportsRateControl': true,
          'supportsPip': false,
        };
      }
      return null;
    });

    // 1. Start with widget-owned controller (controller: null) and switch it into MethodChannel
    //    mode so both owned and external controllers bind the same channel (bound-vs-bound swap).
    await tester.pumpWidget(const VideoShowcaseApp());
    await tester.pumpAndSettle();
    await _scrollAndTap(tester, find.text(VideoDriverMode.methodChannel.label));
    expect(find.text('Last Operation: Queried Capabilities'), findsOneWidget);

    // 2. Swap to external controller running in MethodChannel mode.
    final external = VideoShowcaseController(
      initialMode: VideoDriverMode.methodChannel,
      channelBackend: FlutterVideoChannelBackend(channel: channel),
    );
    addTearDown(external.dispose);
    await external.queryCapabilities();
    external.createSession(kVideoSourcePresets.first.uri);

    await tester.pumpWidget(VideoShowcaseApp(controller: external));
    await tester.pumpAndSettle();

    // External controller's channel handler must still be live after owned controller disposal.
    const codec = StandardMethodCodec();
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      nvVideoFlutterChannelName,
      codec.encodeMethodCall(
        MethodCall('onPrepared', <String, Object?>{
          'sessionId': external.sessionId,
          'sourceGen': 0,
          'durationMs': 30000,
          'width': 1920,
          'height': 1080,
        }),
      ),
      (_) {},
    );
    await tester.pumpAndSettle();
    expect(external.snapshot?.state, VideoPlaybackState.ready);
    expect(external.snapshot?.durationMs, 30000);

    // 3. Swap back to widget-owned controller (controller: null) cleanly.
    await tester.pumpWidget(const VideoShowcaseApp());
    await tester.pumpAndSettle();
    expect(find.text('State: (no active session)'), findsOneWidget);
  });

  test('InMemory looping completion preserves custom playbackRate', () {
    final memoryBackend = ShowcaseMemoryVideoBackend();
    final controller = VideoShowcaseController(
      initialMode: VideoDriverMode.inMemory,
      memoryBackend: memoryBackend,
    );
    addTearDown(controller.dispose);

    controller.createSession(kVideoSourcePresets.first.uri);
    controller.play();
    controller.setPlaybackRate(1.5);
    controller.setLooping(true);
    final player = memoryBackend.playerOf(controller.sessionId)!;
    final rateCountBeforeLoop = player.appliedRates.length;
    controller.simulateEnded();

    expect(controller.snapshot?.state, VideoPlaybackState.playing);
    expect(controller.snapshot?.positionMs, 0);
    expect(controller.snapshot?.playbackRate, closeTo(1.5, 1e-4));
    expect(player.appliedRate, closeTo(1.5, 1e-4));
    expect(player.appliedRates.length, rateCountBeforeLoop + 1);
    expect(player.appliedRates.last, closeTo(1.5, 1e-4));
  });

  testWidgets('ignores stale onPositionUpdate before prepare and ignores switchDriverMode after dispose', (
    tester,
  ) async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'capabilities') {
        return <String, Object?>{
          'supported': true,
          'supportsHardwareDecode': true,
          'supportsExternalTexture': false,
          'supportsRateControl': true,
          'supportsPip': false,
        };
      }
      return null;
    });

    final channelBackend = FlutterVideoChannelBackend(channel: channel);
    final controller = VideoShowcaseController(
      initialMode: VideoDriverMode.methodChannel,
      channelBackend: channelBackend,
    );
    var disposed = false;
    addTearDown(() {
      if (!disposed) controller.dispose();
    });

    controller.createSession(kVideoSourcePresets.first.uri);

    // Before onPrepared arrives, onPositionUpdate must be ignored (!s.prepared guard).
    const codec = StandardMethodCodec();
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      nvVideoFlutterChannelName,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': controller.sessionId,
          'positionMs': 7777,
          'durationMs': 45000,
        }),
      ),
      (_) {},
    );
    expect(controller.snapshot?.positionMs, 0);
    expect(controller.snapshot?.durationMs, 0);

    // Disposing controller then calling switchDriverMode or queryCapabilities must be safe no-ops
    // issuing zero MethodChannel calls.
    var postDisposeCalls = 0;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      postDisposeCalls++;
      return null;
    });
    controller.dispose();
    disposed = true;
    postDisposeCalls = 0;
    await controller.switchDriverMode(VideoDriverMode.inMemory);
    await controller.queryCapabilities();
    expect(controller.driverMode, VideoDriverMode.methodChannel);
    expect(postDisposeCalls, 0);
  });
}
