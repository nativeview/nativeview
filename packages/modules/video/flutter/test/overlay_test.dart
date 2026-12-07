import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_video_flutter/nativeview_video_flutter.dart';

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
  test('nvComputeVideoSurfaceSize and nvVideoResizeModeToBoxFit cover contain/cover/fill', () {
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.contain), BoxFit.contain);
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.cover), BoxFit.cover);
    expect(nvVideoResizeModeToBoxFit(NvVideoResizeMode.fill), BoxFit.fill);

    // 16:9 video in 200x200 container.
    final contain = nvComputeVideoSurfaceSize(const Size(200, 200), 1600, 900, NvVideoResizeMode.contain);
    expect(contain.width, closeTo(200, 1e-6));
    expect(contain.height, closeTo(112.5, 1e-6));

    final cover = nvComputeVideoSurfaceSize(const Size(200, 200), 1600, 900, NvVideoResizeMode.cover);
    expect(cover.height, closeTo(200, 1e-6));
    expect(cover.width, closeTo(355.555, 1e-2));

    final fill = nvComputeVideoSurfaceSize(const Size(200, 200), 1600, 900, NvVideoResizeMode.fill);
    expect(fill, const Size(200, 200));
  });

  testWidgets('positions, clips, transforms, honors resizeMode/FittedBox, and hides Video overlay nodes',
      (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(s1, _videoCfg('https://cdn.example/demo.mp4', autoplay: true));

    final specs = <NvVideoPlatformViewSpec>[];
    final controller = FakeNvCanvasController(
      _videoScene(
        sessionId: sid,
        fit: NvVideoResizeMode.cover,
        controls: false,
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
          return ColoredBox(key: ValueKey<int>(spec.sessionId), color: const Color(0xFF000000));
        },
      ),
    );
    await tester.pump();

    expect(specs.last.sessionId, sid);
    expect(specs.last.boxFit, BoxFit.cover);
    expect(specs.last.controls, isFalse);
    expect(specs.last.posterUri, 'https://cdn.example/poster.jpg');
    expect(host.attachedViewCount(sid), 1);
    expect(find.byType(Transform), findsOneWidget);

    // Once video metadata arrives, overlay rebuilds with FittedBox(fit: BoxFit.cover).
    backend.simulatePrepared(sid, durationMs: 12000, width: 1920, height: 1080);
    await tester.pump();
    final fitted = tester.widget<FittedBox>(find.byType(FittedBox));
    expect(fitted.fit, BoxFit.cover);
    expect(specs.last.videoWidth, 1920);
    expect(specs.last.videoHeight, 1080);

    // Updating resizeMode to fill removes FittedBox and updates backend resizeMode.
    controller.publish(_videoScene(sessionId: sid, fit: NvVideoResizeMode.fill, frameId: 2));
    await tester.pump();
    expect(find.byType(FittedBox), findsNothing);
    expect(backend.playerOf(sid)!.resizeMode, NvVideoResizeMode.fill);

    // Hiding the node unmounts the overlay, detaches view, and auto-pauses (!allowBackgroundAudio).
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
    controller.publish(_videoScene(sessionId: sid, hidden: true, frameId: 3));
    await tester.pump();
    expect(host.attachedViewCount(sid), 0);
    expect(host.playbackState(s1, sid).state, VideoPlaybackState.paused);
    expect(host.sessionCount, 1);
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

  testWidgets('dispatches UiKitView on iOS/macOS and AndroidView on Android', (tester) async {
    final backend = InMemoryVideoBackend();
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);
    final sid = host.createSession(
      nvSurfaceToken(surfaceId: 1, reloadGen: 1),
      _videoCfg('https://cdn.example/plat.mp4'),
    );
    final controller = FakeNvCanvasController(_videoScene(sessionId: sid));
    addTearDown(controller.dispose);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.macOS));
    await tester.pump();
    expect(find.byType(UiKitView), findsOneWidget);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.android));
    await tester.pump();
    expect(find.byType(AndroidView), findsOneWidget);
  });

  testWidgets('FlutterVideoChannelBackend bridges MethodChannel controls and native lifecycle callbacks',
      (tester) async {
    const channel = MethodChannel('test.nv.video.channel');
    final outgoing = <MethodCall>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      outgoing.add(call);
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final backend = FlutterVideoChannelBackend(channel: channel);
    final host = NvVideoHost(backend: backend);
    addTearDown(host.dispose);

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
    expect(outgoing.map((c) => c.method), containsAll(<String>['createPlayer', 'loadSource', 'start', 'setPlaybackRate', 'seekTo']));
  });
}
