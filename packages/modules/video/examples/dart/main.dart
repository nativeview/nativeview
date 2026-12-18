import 'package:nativeview_video_dart/nativeview_video_dart.dart';

void main() {
  final backend = InMemoryVideoBackend();
  final host = NvVideoHost(backend: backend);
  host.registerDefault();

  // #region quickstart
  final video = VideoClient();
  final sid = video.createSession(
    const VideoPlayerConfig(
      sourceUri: 'https://example.com/clip.mp4',
      autoplay: false,
      muted: false,
      looping: false,
      allowBackgroundAudio: false,
      volume: 0.8,
      playbackRate: 1.0,
      progressIntervalMs: 250,
    ),
  );
  // #endregion quickstart

  backend.simulatePrepared(sid, durationMs: 60000, width: 1280, height: 720);
  video.play(sid);
  video.seekMs(sid, 15000);
  final snap = video.playbackState(sid);
  video.closeSession(sid);
  host.dispose();

  assert(snap.state == VideoPlaybackState.playing && snap.positionMs == 15000);
  print('Dart VideoClient example passed: pos=${snap.positionMs}');
}
