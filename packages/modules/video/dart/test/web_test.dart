/// Web-safe test suite verifying `package:nativeview_video_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_video_dart/web.dart';
import 'package:test/test.dart';

final class _RecordingCallbacks implements NvVideoPlatformCallbacks {
  final List<String> events = <String>[];

  @override
  void onBackendPrepared(int sessionId, int sourceGen, int durationMs, int width, int height) =>
      events.add('prepared:$sessionId:$durationMs:${width}x$height');

  @override
  void onBackendCompletion(int sessionId, int sourceGen) => events.add('completed:$sessionId');

  @override
  void onBackendBufferingStart(int sessionId, int sourceGen) => events.add('bufStart:$sessionId');

  @override
  void onBackendBufferingEnd(int sessionId, int sourceGen) => events.add('bufEnd:$sessionId');

  @override
  void onBackendBufferingUpdate(int sessionId, int sourceGen, int percent) =>
      events.add('bufPct:$sessionId:$percent');

  @override
  void onBackendSeekComplete(int sessionId, int sourceGen) => events.add('seekDone:$sessionId');

  @override
  void onBackendVideoSizeChanged(int sessionId, int sourceGen, int width, int height) =>
      events.add('size:$sessionId:${width}x$height');

  @override
  void onBackendError(int sessionId, int sourceGen, int code, String message) =>
      events.add('error:$sessionId:$code:$message');

  @override
  void onBackendPipChanged(int sessionId, bool active, bool rejected, int requestGen) =>
      events.add('pip:$sessionId:$active:$rejected:$requestGen');
}

void main() {
  test('NvVideoUriPolicy validates schemes, volumes, playback rates, and web blob: policy', () {
    expect(NvVideoUriPolicy.maxUriBytes, NvVideoPolicy.videoMaxUriBytes);
    expect(NvVideoUriPolicy.validateMediaUri('  HTTPS://Example.COM/a.mp4'), 'HTTPS://Example.COM/a.mp4');
    expect(NvVideoUriPolicy.normalizeSchemeForPlatform('HTTPS://Example.COM/a.mp4'), 'https://Example.COM/a.mp4');
    expect(NvVideoUriPolicy.isSafeMediaUri('blob:https://example.com/123'), isFalse);
    expect(
      NvVideoUriPolicy.isSafeMediaUri('blob:https://example.com/123', policy: NvMediaUriSchemePolicy.web),
      isTrue,
    );
    expect(NvVideoUriPolicy.isSafeMediaUri('javascript:alert(1)'), isFalse);
    expect(NvVideoUriPolicy.isSafeMediaUri('https://example.com/has space.mp4'), isFalse);
    expect(NvVideoUriPolicy.validateVolume(1.5), 1.0);
    expect(NvVideoUriPolicy.validateVolume(-0.2), 0.0);
    expect(() => NvVideoUriPolicy.validateVolume(double.nan), throwsA(isA<Exception>()));
    expect(NvVideoUriPolicy.validatePlaybackRate(32.0), NvVideoUriPolicy.maxPlaybackRate);
    expect(NvVideoUriPolicy.validatePlaybackRate(0.01), NvVideoUriPolicy.minPlaybackRate);
    expect(() => NvVideoUriPolicy.validatePlaybackRate(0.0), throwsA(isA<Exception>()));
  });

  test('InMemoryVideoBackend, UnsupportedVideoBackend, and table metadata work without dart:ffi', () {
    expect(NvVideoTables.all, isNotEmpty);
    expect(VideoPlayerTable.words, 14);
    expect(normalizeVideoResizeMode(NvVideoResizeMode.cover), NvVideoResizeMode.cover);
    expect(normalizeVideoResizeMode(999), NvVideoResizeMode.contain);
    expect(VideoPlaybackState.fromRaw(VideoPlaybackState.playing.rawValue), VideoPlaybackState.playing);

    const unsupported = UnsupportedVideoBackend();
    expect(unsupported.capabilities().supported, isFalse);
    expect(() => unsupported.createPlayer(1), throwsA(isA<Exception>()));

    final cb = _RecordingCallbacks();
    final backend = InMemoryVideoBackend()..attachCallbacks(cb);
    expect(backend.capabilities().supported, isTrue);
    backend.createPlayer(1);
    backend.loadSource(1, 1, 'https://example.com/clip.mp4');
    backend.simulatePrepared(1, durationMs: 12000, width: 1280, height: 720);
    backend.start(1);
    backend.seekTo(1, 3000);
    backend.setPlaybackRate(1, 1.5);
    backend.setViewPresentation(
      1,
      controls: false,
      posterUri: 'https://example.com/poster.jpg',
      sampling: NvImageSampling.linear,
    );
    final player = backend.playerOf(1)!;
    expect(player.playing, isTrue);
    expect(player.positionMs, 3000);
    expect(player.appliedRate, 1.5);
    expect(cb.events, containsAllInOrder(<String>['prepared:1:12000:1280x720', 'seekDone:1']));
    backend.releasePlayer(1);
    expect(backend.playerCount, 0);
  });
}
