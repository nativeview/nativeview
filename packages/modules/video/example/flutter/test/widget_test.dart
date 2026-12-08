import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/web.dart';
import 'package:video_showcase_flutter/main.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  const channel = MethodChannel(kVideoShowcaseChannelName);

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

  testWidgets('exercises WebSafeVideoChannelBackend over mocked MethodChannel', (tester) async {
    final invokedMethods = <String>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      invokedMethods.add(call.method);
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

    final channelBackend = WebSafeVideoChannelBackend(channel: channel);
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
    expect(invokedMethods, containsAll(<String>['capabilities', 'createPlayer', 'loadSource']));

    // Simulate inbound native onPrepared callback over the channel.
    final codec = const StandardMethodCodec();
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
      kVideoShowcaseChannelName,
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

    controller.play();
    controller.seekMs(5000);
    controller.setPlaybackRate(1.5);
    controller.closeSession();
    await tester.pumpAndSettle();
    expect(invokedMethods, containsAll(<String>['start', 'seekTo', 'setPlaybackRate', 'releasePlayer']));
  });
}
