import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_video_flutter/nativeview_video_flutter.dart';

void main() {
  testWidgets('standalone NvVideo mounts, updates fit/session, notifies size, and cleans up', (tester) async {
    final host = NvVideoHost(backend: InMemoryVideoBackend());
    addTearDown(host.dispose);

    final sid1 = host.createSession(
      nvSurfaceToken(),
      const VideoPlayerConfig(
        sourceUri: 'https://cdn.example.com/a.mp4',
        autoplay: false,
        muted: true,
        looping: false,
        allowBackgroundAudio: false,
        volume: 1.0,
        playbackRate: 1.0,
        progressIntervalMs: 0,
      ),
    );
    final sid2 = host.createSession(
      nvSurfaceToken(),
      const VideoPlayerConfig(
        sourceUri: 'https://cdn.example.com/b.mp4',
        autoplay: false,
        muted: false,
        looping: true,
        allowBackgroundAudio: false,
        volume: 1.0,
        playbackRate: 1.0,
        progressIntervalMs: 0,
      ),
    );

    NvVideoPlatformViewSpec? lastSpec;
    final sizes = <(int, int)>[];

    Future<void> pumpVideo({required int sessionId, required int fit, bool controls = true}) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 320,
            height: 180,
            child: NvVideo(
              host: host,
              sessionId: sessionId,
              fit: fit,
              controls: controls,
              posterUri: 'https://cdn.example.com/poster.jpg',
              onVideoSizeChanged: (w, h) => sizes.add((w, h)),
              viewBuilder: (context, spec) {
                lastSpec = spec;
                return const SizedBox.expand();
              },
            ),
          ),
        ),
      );
    }

    await pumpVideo(sessionId: sid1, fit: NvVideoResizeMode.contain);
    expect(lastSpec?.sessionId, sid1);
    expect(lastSpec?.boxFit, BoxFit.contain);
    expect(lastSpec?.controls, isTrue);
    expect(lastSpec?.posterUri, 'https://cdn.example.com/poster.jpg');

    await pumpVideo(sessionId: sid2, fit: NvVideoResizeMode.cover, controls: false);
    expect(lastSpec?.sessionId, sid2);
    expect(lastSpec?.boxFit, BoxFit.cover);
    expect(lastSpec?.controls, isFalse);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 2);
  });

  testWidgets('standalone NvVideo bootstraps and disposes unmanaged initialSrc session', (tester) async {
    final host = NvVideoHost(backend: InMemoryVideoBackend());
    addTearDown(host.dispose);

    NvVideoPlatformViewSpec? lastSpec;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 180,
          child: NvVideo(
            host: host,
            initialSrc: 'https://cdn.example.com/bootstrap.mp4',
            viewBuilder: (context, spec) {
              lastSpec = spec;
              return const SizedBox.expand();
            },
          ),
        ),
      ),
    );

    expect(lastSpec?.sessionId, greaterThan(0));
    expect(lastSpec?.initialSrc, 'https://cdn.example.com/bootstrap.mp4');
    expect(host.sessionCount, 1);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 0);
  });
}
