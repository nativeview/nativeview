import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_video_flutter/nativeview_video_flutter.dart';

final class _IdentityProbe extends StatefulWidget {
  const _IdentityProbe({super.key, required this.onInit, required this.onDispose});

  final VoidCallback onInit;
  final VoidCallback onDispose;

  @override
  State<_IdentityProbe> createState() => _IdentityProbeState();
}

class _IdentityProbeState extends State<_IdentityProbe> {
  @override
  void initState() {
    super.initState();
    widget.onInit();
  }

  @override
  void dispose() {
    widget.onDispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => const ColoredBox(color: Color(0xFF000000));
}

final class _FailOnceResetBackend extends InMemoryVideoBackend {
  bool failNextReset = false;
  int resetAttempts = 0;

  @override
  void resetPlayer(int sessionId) {
    resetAttempts++;
    if (failNextReset) {
      failNextReset = false;
      throw DirectException(ModStatus.ioError.code, 'transient reset error');
    }
    super.resetPlayer(sessionId);
  }
}

final class _RecordingVideoSink implements NvVideoEventSink {
  final List<(int code, String message)> errors = <(int, String)>[];

  @override
  void onReady(NvSurfaceToken surface, int sessionId, int durationMs, int width, int height) {}

  @override
  void onStateChanged(NvSurfaceToken surface, int sessionId, VideoPlaybackState state) {}

  @override
  void onProgress(NvSurfaceToken surface, int sessionId, int positionMs, int durationMs, int bufferedMs) {}

  @override
  void onEnded(NvSurfaceToken surface, int sessionId) {}

  @override
  void onError(NvSurfaceToken surface, int sessionId, int code, String message) => errors.add((code, message));
}

final _videoShape = TableShape(
  VideoPlayerTable.key,
  VideoPlayerTable.words,
  !VideoPlayerTable.dense,
  VideoPlayerTable.defaults,
);

SceneReader _videoScene({
  int sessionId = 0,
  int fit = NvVideoResizeMode.contain,
  bool controls = true,
  int sampling = NvImageSampling.auto,
  String posterUri = '',
  String initialSrc = '',
  Rect rect = const Rect.fromLTWH(16, 20, 240, 135),
  Rect? clipParentRect,
  bool hidden = false,
  bool disabled = false,
  double? scaleX,
  int frameId = 1,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 320, 240));
  var parent = root;
  if (clipParentRect != null) {
    parent = b.node(clipParentRect, parent: root);
    b.bits(visualShape, parent, VisualTable.overflowX, NvOverflow.hidden);
    b.bits(visualShape, parent, VisualTable.overflowY, NvOverflow.hidden);
  }
  final n = b.node(rect, parent: parent);
  b
    ..bits(_videoShape, n, VideoPlayerTable.sessionId, sessionId)
    ..bits(_videoShape, n, VideoPlayerTable.fit, fit)
    ..bits(_videoShape, n, VideoPlayerTable.controls, controls ? 1 : 0)
    ..bits(_videoShape, n, VideoPlayerTable.sampling, sampling)
    ..str(_videoShape, n, VideoPlayerTable.posterUri, posterUri)
    ..str(_videoShape, n, VideoPlayerTable.initialSrc, initialSrc);
  if (hidden) {
    b.bits(visualShape, n, VisualTable.visibility, NvVisibility.hidden);
  }
  if (disabled) {
    b.bits(interactionShape, n, InteractionTable.disabled, 1);
  }
  if (scaleX != null) {
    b.f32(transformShape, n, TransformTable.scaleX, scaleX);
  }
  return b.build(frameId: Key64(frameId, 0));
}

Widget _wrapCanvas(
  FakeNvCanvasController controller,
  NvVideoHost host, {
  NvVideoWidgetBuilder? viewBuilder,
  TargetPlatform? platformOverride,
}) =>
    Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 320,
        height: 240,
        child: NvCanvasView(
          controller: controller,
          overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
            NvVideoPlayerTableOverlay(
              host: host,
              viewBuilder: viewBuilder,
              platformOverride: platformOverride,
            ),
          ],
        ),
      ),
    );

VideoPlayerConfig _videoCfg(String uri, {bool autoplay = false, bool allowBackgroundAudio = false}) =>
    VideoPlayerConfig(
      sourceUri: uri,
      autoplay: autoplay,
      muted: false,
      looping: false,
      allowBackgroundAudio: allowBackgroundAudio,
      volume: 1.0,
      playbackRate: 1.0,
      progressIntervalMs: 0,
    );

void main() {
  test('nvVideoResizeModeToBoxFit covers contain/cover/fill', () {
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.contain), BoxFit.contain);
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.cover), BoxFit.cover);
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.fill), BoxFit.fill);
  });

  testWidgets('preserves PlatformView identity across metadata and fit changes, validates posterUri, and forwards live props',
      (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(s1, _videoCfg('https://cdn.example/demo.mp4', autoplay: true));

    final specs = <NvVideoPlatformViewSpec>[];
    var probeInits = 0;
    var probeDisposes = 0;
    final controller = FakeNvCanvasController(
      _videoScene(
        sessionId: sid,
        fit: NvVideoResizeMode.cover,
        controls: false,
        sampling: NvImageSampling.linear,
        posterUri: 'https://cdn.example/poster.jpg',
        clipParentRect: const Rect.fromLTWH(8, 8, 160, 100),
        disabled: true,
        scaleX: 1.5,
      ),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      _wrapCanvas(
        controller,
        host,
        viewBuilder: (context, spec) {
          specs.add(spec);
          return _IdentityProbe(
            key: ValueKey<int>(spec.sessionId),
            onInit: () => probeInits++,
            onDispose: () => probeDisposes++,
          );
        },
      ),
    );
    await tester.pump();

    expect(probeInits, 1);
    expect(probeDisposes, 0);
    expect(specs.last.sessionId, sid);
    expect(specs.last.boxFit, BoxFit.cover);
    expect(specs.last.controls, isFalse);
    expect(specs.last.posterUri, 'https://cdn.example/poster.jpg');
    expect(backend.playerOf(sid)!.controls, isFalse);
    expect(backend.playerOf(sid)!.posterUri, 'https://cdn.example/poster.jpg');
    expect(backend.playerOf(sid)!.sampling, NvImageSampling.linear);
    expect(host.attachedViewCount(sid), 1);
    expect(find.byType(Transform), findsOneWidget);
    expect(find.byType(FittedBox), findsNothing);

    // When 4K video metadata arrives, PlatformView Element identity MUST NOT be reparented or recreated.
    backend.simulatePrepared(sid, durationMs: 12000, width: 3840, height: 2160);
    await tester.pump();
    expect(probeInits, 1, reason: 'PlatformView must stay mounted without recreation on metadata');
    expect(probeDisposes, 0);
    expect(find.byType(FittedBox), findsNothing);
    expect(specs.last.videoWidth, 3840);
    expect(specs.last.videoHeight, 2160);

    // Updating resizeMode, controls, sampling, and posterUri (incl. blocked scheme sanitized to '')
    // forwards live updates to the backend without recreating the PlatformView.
    controller.publish(_videoScene(
      sessionId: sid,
      fit: NvVideoResizeMode.fill,
      controls: true,
      sampling: NvImageSampling.nearest,
      posterUri: 'javascript:alert(1)',
      clipParentRect: const Rect.fromLTWH(8, 8, 160, 100),
      disabled: true,
      scaleX: 1.5,
      frameId: 2,
    ));
    await tester.pump();
    expect(probeInits, 1);
    expect(probeDisposes, 0);
    expect(backend.playerOf(sid)!.resizeMode, NvVideoResizeMode.fill);
    expect(backend.playerOf(sid)!.controls, isTrue);
    expect(backend.playerOf(sid)!.sampling, NvImageSampling.nearest);
    expect(backend.playerOf(sid)!.posterUri, '');
    expect(specs.last.posterUri, '');
    expect(specs.last.creationParams['posterUri'], '');

    // Switching back to contain keeps Element identity intact.
    controller.publish(_videoScene(
      sessionId: sid,
      fit: NvVideoResizeMode.contain,
      posterUri: 'https://cdn.example/poster2.jpg',
      clipParentRect: const Rect.fromLTWH(8, 8, 160, 100),
      disabled: true,
      scaleX: 1.5,
      frameId: 3,
    ));
    await tester.pump();
    expect(probeInits, 1);
    expect(probeDisposes, 0);
    expect(backend.playerOf(sid)!.resizeMode, NvVideoResizeMode.contain);
    expect(backend.playerOf(sid)!.posterUri, 'https://cdn.example/poster2.jpg');

    // Hiding the node unmounts the overlay, detaches view, and auto-pauses (!allowBackgroundAudio).
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
    controller.publish(_videoScene(sessionId: sid, hidden: true, frameId: 4));
    await tester.pump();
    expect(host.attachedViewCount(sid), 0);
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.paused);
    expect(host.sessionCount, 1);
  });

  testWidgets('attaching an already-prepared session does not throw synchronous setState during build',
      (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid1 = host.createSession(s1, _videoCfg('https://cdn.example/pre1.mp4'));
    final sid2 = host.createSession(s1, _videoCfg('https://cdn.example/pre2.mp4'));
    backend.simulatePrepared(sid1, durationMs: 5000, width: 1920, height: 1080);
    backend.simulatePrepared(sid2, durationMs: 5000, width: 1280, height: 720);

    final specs = <NvVideoPlatformViewSpec>[];
    final controller = FakeNvCanvasController(_videoScene(sessionId: sid1, frameId: 1));
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      _wrapCanvas(controller, host, viewBuilder: (_, spec) {
        specs.add(spec);
        return const SizedBox.expand();
      }),
    );
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(specs.last.videoWidth, 1920);
    expect(specs.last.videoHeight, 1080);

    // Swapping via didUpdateWidget to another already-prepared session also avoids setState during build.
    controller.publish(_videoScene(sessionId: sid2, frameId: 2));
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(specs.last.videoWidth, 1280);
    expect(specs.last.videoHeight, 720);
  });

  testWidgets('SSR initial_src bootstrap, live handle swap, allowBackgroundAudio, and dispose cleanup',
      (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

    final specs = <NvVideoPlatformViewSpec>[];
    final controller = FakeNvCanvasController(
      _videoScene(sessionId: 0, initialSrc: 'javascript:alert(1)', frameId: 1),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      _wrapCanvas(
        controller,
        host,
        viewBuilder: (context, spec) {
          specs.add(spec);
          return SizedBox.expand(key: ValueKey<String>('vid-${spec.sessionId}'));
        },
      ),
    );
    await tester.pump();
    expect(host.sessionCount, 0);
    expect(specs.last.initialSrc, '');
    expect(specs.last.creationParams['initialSrc'], '');

    // Safe initial_src bootstraps a session.
    controller.publish(_videoScene(sessionId: 0, initialSrc: 'https://cdn.example/ssr1.mp4', frameId: 2));
    await tester.pump();
    expect(host.sessionCount, 1);
    final bootSid = specs.last.sessionId;
    expect(bootSid, greaterThan(0));
    expect(backend.playerOf(bootSid)!.loadedUri, 'https://cdn.example/ssr1.mp4');

    // Updating initial_src updates source in place.
    controller.publish(_videoScene(sessionId: 0, initialSrc: 'https://cdn.example/ssr2.mp4', frameId: 3));
    await tester.pump();
    expect(host.sessionCount, 1);
    expect(specs.last.sessionId, bootSid);
    expect(backend.playerOf(bootSid)!.loadedUri, 'https://cdn.example/ssr2.mp4');

    // Swap from bootstrap to managed sessions (m1 pauses on detach; m2 allows background audio).
    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final m1 = host.createSession(s1, _videoCfg('https://cdn.example/m1.mp4', autoplay: true));
    final m2 = host.createSession(
      s1,
      _videoCfg('https://cdn.example/m2.mp4', autoplay: true, allowBackgroundAudio: true),
    );
    backend.simulatePrepared(m1, durationMs: 5000, width: 640, height: 360);
    backend.simulatePrepared(m2, durationMs: 5000, width: 640, height: 360);

    controller.publish(_videoScene(sessionId: m1, frameId: 4));
    await tester.pump();
    expect(host.sessionCount, 2, reason: 'bootstrap closed, both managed sessions live');
    expect(host.attachedViewCount(m1), 1);

    // Swapping m1 -> m2 detaches m1 (auto-pausing m1) and attaches m2.
    controller.publish(_videoScene(sessionId: m2, frameId: 5));
    await tester.pump();
    expect(host.attachedViewCount(m1), 0);
    expect(host.playbackState(s1, m1).state, VideoPlaybackState.paused);
    expect(host.attachedViewCount(m2), 1);
    expect(host.playbackState(s1, m2).state, VideoPlaybackState.playing);

    // Disposing overlay detaches m2, which keeps playing because allowBackgroundAudio == true.
    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.attachedViewCount(m2), 0);
    expect(host.playbackState(s1, m2).state, VideoPlaybackState.playing);

    // Disposing an SSR bootstrap overlay closes its owned session cleanly.
    final bootController = FakeNvCanvasController(
      _videoScene(sessionId: 0, initialSrc: 'https://cdn.example/boot-dispose.mp4', frameId: 6),
    );
    addTearDown(bootController.dispose);
    await tester.pumpWidget(
      _wrapCanvas(bootController, host, viewBuilder: (_, spec) => const SizedBox.expand()),
    );
    await tester.pump();
    expect(host.sessionCount, 3);
    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 2);
  });

  testWidgets('SSR bootstrap setSource failure preserves previous URI for retry and unbound renders SizedBox.shrink',
      (tester) async {
    final backend = _FailOnceResetBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

    final unboundCtrl = FakeNvCanvasController(
      _videoScene(sessionId: 0, initialSrc: 'javascript:alert(1)', frameId: 1),
    );
    addTearDown(unboundCtrl.dispose);
    await tester.pumpWidget(_wrapCanvas(unboundCtrl, host, platformOverride: TargetPlatform.iOS));
    await tester.pump();
    expect(find.byType(UiKitView), findsNothing);
    expect(find.byType(AppKitView), findsNothing);
    expect(find.byType(AndroidView), findsNothing);

    final bootCtrl = FakeNvCanvasController(
      _videoScene(sessionId: 0, initialSrc: 'https://cdn.example/retry1.mp4', frameId: 2),
    );
    addTearDown(bootCtrl.dispose);
    final specs = <NvVideoPlatformViewSpec>[];
    await tester.pumpWidget(
      _wrapCanvas(bootCtrl, host, viewBuilder: (_, spec) {
        specs.add(spec);
        return const SizedBox.expand();
      }),
    );
    await tester.pump();
    final sid = specs.last.sessionId;
    expect(backend.playerOf(sid)!.loadedUri, 'https://cdn.example/retry1.mp4');

    backend.failNextReset = true;
    bootCtrl.publish(_videoScene(sessionId: 0, initialSrc: 'https://cdn.example/retry2.mp4', frameId: 3));
    await tester.pump();
    expect(backend.resetAttempts, 1);
    expect(backend.playerOf(sid)!.loadedUri, 'https://cdn.example/retry1.mp4');

    bootCtrl.publish(_videoScene(
      sessionId: 0,
      initialSrc: 'https://cdn.example/retry2.mp4',
      controls: false,
      frameId: 4,
    ));
    await tester.pump();
    expect(backend.resetAttempts, 2);
    expect(backend.playerOf(sid)!.loadedUri, 'https://cdn.example/retry2.mp4');
  });

  testWidgets('dispatches UiKitView on iOS, AppKitView on macOS, and AndroidView on Android', (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);
    final sid = host.createSession(
      nvSurfaceToken(surfaceId: 1, reloadGen: 1),
      _videoCfg('https://cdn.example/plat.mp4'),
    );
    final controller = FakeNvCanvasController(_videoScene(sessionId: sid));
    addTearDown(controller.dispose);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.iOS));
    await tester.pump();
    expect(find.byType(UiKitView), findsOneWidget);
    expect(find.byType(AppKitView), findsNothing);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.macOS));
    await tester.pump();
    expect(find.byType(AppKitView), findsOneWidget);
    expect(find.byType(UiKitView), findsNothing);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.android));
    await tester.pump();
    expect(find.byType(AndroidView), findsOneWidget);
  });

  testWidgets('FlutterVideoChannelBackend defaults unsupported, maps MissingPluginException, tracks sourceGen, isolates teardown errors, and uses unique viewIds',
      (tester) async {
    // 1. Unbound channel defaults supported=false and maps MissingPluginException -> ModStatus.unsupported.
    const unboundChannel = MethodChannel('test.nv.video.unbound');
    final unboundBackend = FlutterVideoChannelBackend(channel: unboundChannel);
    addTearDown(unboundBackend.dispose);
    expect(unboundBackend.capabilities().supported, isFalse);
    expect(unboundBackend.capabilities().supportsRateControl, isFalse);
    await tester.runAsync(() async {
      await expectLater(
        unboundBackend.refreshCapabilities(),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
    });

    // 2. Mocked channel testing refreshCapabilities, sourceGen tracking, benign error isolation, and monotonic viewIds.
    const channel = MethodChannel('test.nv.video.channel');
    final outgoing = <MethodCall>[];
    var failSeek = false;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      outgoing.add(call);
      if (call.method == 'capabilities') {
        return <String, Object?>{
          'supported': true,
          'supportsHardwareDecode': true,
          'supportsExternalTexture': true,
          'supportsRateControl': true,
          'supportsPip': false,
        };
      }
      if (call.method == 'setResizeMode' || call.method == 'detachView') {
        throw PlatformException(code: 'IO_ERR', message: 'benign view op failure');
      }
      if (call.method == 'seekTo' && failSeek) {
        throw MissingPluginException('video seek plugin missing');
      }
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final backend = FlutterVideoChannelBackend(channel: channel);
    final sink = _RecordingVideoSink();
    final host = NvVideoHost(backend: backend, eventSink: sink);
    addTearDown(host.dispose);

    expect(host.capabilities(nvSurfaceToken()).supported, isFalse);
    await backend.refreshCapabilities();
    expect(host.capabilities(nvSurfaceToken()).supported, isTrue);
    expect(host.capabilities(nvSurfaceToken()).supportsRateControl, isTrue);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(s1, _videoCfg('https://cdn.example/chan.mp4', autoplay: true));

    const codec = StandardMethodCodec();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPrepared', <String, Object?>{
          'sessionId': sid,
          'sourceGen': 0,
          'durationMs': 9000,
          'width': 1280,
          'height': 720,
        }),
      ),
      (_) {},
    );
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
    expect(host.playbackState(s1, sid).durationMs, 9000);

    host.setPlaybackRate(s1, sid, 1.5);
    host.seekMs(s1, sid, 4000);

    // Benign setResizeMode / detachView failures must NOT transition session to Failed.
    final tok1 = Object();
    final tok2 = Object();
    host.attachSessionView(sid, tok1, resizeMode: NvVideoResizeMode.cover);
    host.attachSessionView(sid, tok2, resizeMode: NvVideoResizeMode.contain);
    host.detachSessionView(sid, tok1);
    await tester.pump();
    expect(sink.errors, isEmpty);
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);

    final attachIds = outgoing
        .where((c) => c.method == 'attachView')
        .map((c) => (c.arguments as Map<Object?, Object?>)['viewId'])
        .toList();
    expect(attachIds, <Object?>[1, 2]);
    final detachId = (outgoing.firstWhere((c) => c.method == 'detachView').arguments as Map<Object?, Object?>)['viewId'];
    expect(detachId, 1);

    // Advance sourceGen via setSource (gen=1), prepare gen=1, then fail seekTo -> error MUST match gen=1 and fail session.
    host.setSource(s1, sid, 'https://cdn.example/chan2.mp4');
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPrepared', <String, Object?>{
          'sessionId': sid,
          'sourceGen': 1,
          'durationMs': 6000,
          'width': 640,
          'height': 360,
        }),
      ),
      (_) {},
    );
    failSeek = true;
    host.seekMs(s1, sid, 1200);
    await tester.pump();
    expect(sink.errors.length, 1);
    expect(sink.errors.single.$1, ModStatus.unsupported.code);
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.failed);

    expect(outgoing.map((c) => c.method), containsAll(<String>['createPlayer', 'loadSource', 'start', 'setPlaybackRate', 'seekTo']));
  });

  testWidgets('FlutterVideoChannelBackend safe bind/unbind does not clobber newer handler and delivers onPositionUpdate',
      (tester) async {
    const channel = MethodChannel('test.nv.video.safe_bind');
    const codec = StandardMethodCodec();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async => null);
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final updates1 = <(int, int, int?)>[];
    final updates2 = <(int, int, int?)>[];

    final backend1 = FlutterVideoChannelBackend(channel: channel);
    final host1 = NvVideoHost(backend: backend1);
    backend1.onPositionUpdate = (sid, pos, dur) => updates1.add((sid, pos, dur));
    final sid1 = host1.createSession(nvSurfaceToken(surfaceId: 1, reloadGen: 1), _videoCfg('https://cdn.example/a.mp4'));

    // Second live controller/backend binds the same channel.
    final backend2 = FlutterVideoChannelBackend(channel: channel);
    final host2 = NvVideoHost(backend: backend2);
    addTearDown(host2.dispose);
    backend2.onPositionUpdate = (sid, pos, dur) => updates2.add((sid, pos, dur));
    final sid2 = host2.createSession(nvSurfaceToken(surfaceId: 1, reloadGen: 1), _videoCfg('https://cdn.example/b.mp4'));

    // Disposing the older backend MUST NOT clobber backend2's channel handler.
    host1.dispose();

    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid2,
          'positionMs': 12345,
          'durationMs': 60000,
        }),
      ),
      (_) {},
    );

    expect(updates1, isEmpty);
    expect(updates2, <(int, int, int?)>[(sid2, 12345, 60000)]);
    expect(backend2.currentPositionMs(sid2), 12345);
    expect(backend2.durationMs(sid2), 60000);
    expect(sid1, isNonZero);
  });

  testWidgets(
      'FlutterVideoChannelBackend LIFO stack restores earlier live handler on transient dispose and validates onPositionUpdate',
      (tester) async {
    const channel = MethodChannel('test.nv.video.lifo_and_pos');
    const codec = StandardMethodCodec();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async => null);
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final updates1 = <(int, int, int?)>[];
    final updates2 = <(int, int, int?)>[];

    final backend1 = FlutterVideoChannelBackend(channel: channel);
    final host1 = NvVideoHost(backend: backend1);
    addTearDown(host1.dispose);
    backend1.onPositionUpdate = (sid, pos, dur) => updates1.add((sid, pos, dur));
    final sid1 = host1.createSession(
      nvSurfaceToken(surfaceId: 1, reloadGen: 1),
      _videoCfg('https://cdn.example/first.mp4'),
    );

    // Mount a transient newer backend2 on the same channel, then dispose backend2.
    final backend2 = FlutterVideoChannelBackend(channel: channel);
    final host2 = NvVideoHost(backend: backend2);
    backend2.onPositionUpdate = (sid, pos, dur) => updates2.add((sid, pos, dur));
    host2.dispose();

    // Earlier live backend1 must automatically resume receiving MethodChannel messages.
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid1,
          'sourceGen': 0,
          'positionMs': -500,
          'durationMs': 40000,
        }),
      ),
      (_) {},
    );
    expect(updates2, isEmpty);
    expect(updates1, <(int, int, int?)>[(sid1, 0, 40000)]);
    expect(backend1.currentPositionMs(sid1), 0);
    expect(backend1.durationMs(sid1), 40000);

    // Advance sourceGen to 1, then send a stale sourceGen=0 onPositionUpdate -> MUST be ignored.
    host1.setSource(nvSurfaceToken(surfaceId: 1, reloadGen: 1), sid1, 'https://cdn.example/second.mp4');
    updates1.clear();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid1,
          'sourceGen': 0,
          'positionMs': 9999,
          'durationMs': 40000,
        }),
      ),
      (_) {},
    );
    expect(updates1, isEmpty);
    expect(backend1.currentPositionMs(sid1), 0);

    // Matching sourceGen=1 is delivered normally.
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid1,
          'sourceGen': 1,
          'positionMs': 3200,
          'durationMs': 20000,
        }),
      ),
      (_) {},
    );
    expect(updates1, <(int, int, int?)>[(sid1, 3200, 20000)]);
    expect(backend1.currentPositionMs(sid1), 3200);
    expect(backend1.durationMs(sid1), 20000);
  });

  testWidgets(
      'FlutterVideoChannelBackend drops unknown/released onPositionUpdate ticks, sanitizes negative durationMs, and guards refreshCapabilities after dispose',
      (tester) async {
    const channel = MethodChannel('test.nv.video.pos_and_dispose');
    const codec = StandardMethodCodec();
    var capabilityCalls = 0;
    Completer<Map<String, Object?>?>? pendingCaps;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'capabilities') {
        capabilityCalls++;
        if (pendingCaps != null) return pendingCaps.future;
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
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final updates = <(int, int, int?)>[];
    final backend = FlutterVideoChannelBackend(
      channel: channel,
      onPositionUpdate: (sid, pos, dur) => updates.add((sid, pos, dur)),
    );
    final host = NvVideoHost(backend: backend);
    var hostDisposed = false;
    addTearDown(() {
      if (!hostDisposed) host.dispose();
    });

    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(surface, _videoCfg('https://cdn.example/sanitize.mp4'));

    // 1. Unknown session id tick must be ignored before calling onPositionUpdate.
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid + 999,
          'sourceGen': 0,
          'positionMs': 5000,
          'durationMs': 30000,
        }),
      ),
      (_) {},
    );
    expect(updates, isEmpty);

    // 2. Valid positive duration populates cache, then negative durationMs (-1) sanitizes to null
    //    in both cache (preserved) and onPositionUpdate callback.
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid,
          'sourceGen': 0,
          'positionMs': 1000,
          'durationMs': 25000,
        }),
      ),
      (_) {},
    );
    expect(updates, <(int, int, int?)>[(sid, 1000, 25000)]);
    expect(backend.durationMs(sid), 25000);

    updates.clear();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid,
          'sourceGen': 0,
          'positionMs': 2000,
          'durationMs': -1,
        }),
      ),
      (_) {},
    );
    expect(updates, <(int, int, int?)>[(sid, 2000, null)]);
    expect(backend.currentPositionMs(sid), 2000);
    expect(backend.durationMs(sid), 25000);

    // 3. After releasePlayer / closeSession, late ticks for the released session must be dropped.
    host.closeSession(surface, sid);
    updates.clear();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onPositionUpdate', <String, Object?>{
          'sessionId': sid,
          'sourceGen': 0,
          'positionMs': 3000,
          'durationMs': 25000,
        }),
      ),
      (_) {},
    );
    expect(updates, isEmpty);

    // 4. Disposing while refreshCapabilities() is in-flight ignores the late response,
    //    and calling refreshCapabilities() after dispose issues zero channel calls.
    pendingCaps = Completer<Map<String, Object?>?>();
    final inflight = backend.refreshCapabilities();
    expect(capabilityCalls, 1);

    host.dispose();
    hostDisposed = true;
    pendingCaps.complete(<String, Object?>{
      'supported': true,
      'supportsHardwareDecode': true,
      'supportsExternalTexture': true,
      'supportsRateControl': true,
      'supportsPip': true,
    });
    await inflight;
    expect(backend.capabilities().supported, isFalse);

    pendingCaps = null;
    await backend.refreshCapabilities();
    expect(capabilityCalls, 1);
  });
}
