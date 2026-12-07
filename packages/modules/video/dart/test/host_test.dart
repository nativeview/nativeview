import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';
import 'package:test/test.dart';

final class _RecordedVideoEvent {
  const _RecordedVideoEvent(this.kind, this.surfaceId, this.sessionId, this.fields);

  final String kind;
  final int surfaceId;
  final int sessionId;
  final Map<String, Object?> fields;
}

final class _RecordingVideoSink implements NvVideoEventSink {
  final List<_RecordedVideoEvent> events = <_RecordedVideoEvent>[];

  @override
  void onReady(NvSurfaceToken surface, int sessionId, int durationMs, int width, int height) =>
      events.add(_RecordedVideoEvent('ready', surface.surfaceId, sessionId, <String, Object?>{
        'durationMs': durationMs,
        'width': width,
        'height': height,
      }));

  @override
  void onStateChanged(NvSurfaceToken surface, int sessionId, VideoPlaybackState state) =>
      events.add(_RecordedVideoEvent('state', surface.surfaceId, sessionId, <String, Object?>{
        'state': state,
      }));

  @override
  void onProgress(NvSurfaceToken surface, int sessionId, int positionMs, int durationMs, int bufferedMs) =>
      events.add(_RecordedVideoEvent('progress', surface.surfaceId, sessionId, <String, Object?>{
        'positionMs': positionMs,
        'durationMs': durationMs,
        'bufferedMs': bufferedMs,
      }));

  @override
  void onEnded(NvSurfaceToken surface, int sessionId) =>
      events.add(_RecordedVideoEvent('ended', surface.surfaceId, sessionId, const <String, Object?>{}));

  @override
  void onError(NvSurfaceToken surface, int sessionId, int code, String message) =>
      events.add(_RecordedVideoEvent('error', surface.surfaceId, sessionId, <String, Object?>{
        'code': code,
        'message': message,
      }));
}

final class _ManualTimer implements NvVideoTimerHandle {
  _ManualTimer(this.interval, this.onTick);

  final Duration interval;
  final void Function() onTick;
  bool cancelled = false;

  void fire() {
    if (!cancelled) onTick();
  }

  @override
  void cancel() {
    cancelled = true;
  }
}

final class _FakeTimerClock {
  final List<_ManualTimer> timers = <_ManualTimer>[];

  NvVideoTimerHandle call(Duration interval, void Function() onTick) {
    final t = _ManualTimer(interval, onTick);
    timers.add(t);
    return t;
  }

  int get activeCount => timers.where((t) => !t.cancelled).length;
}

VideoPlayerConfig _cfg({
  String sourceUri = '',
  bool autoplay = false,
  bool muted = false,
  bool looping = false,
  bool allowBackgroundAudio = false,
  double volume = 1.0,
  double playbackRate = 1.0,
  int progressIntervalMs = 0,
}) =>
    VideoPlayerConfig(
      sourceUri: sourceUri,
      autoplay: autoplay,
      muted: muted,
      looping: looping,
      allowBackgroundAudio: allowBackgroundAudio,
      volume: volume,
      playbackRate: playbackRate,
      progressIntervalMs: progressIntervalMs,
    );

final class _SyncPreparingVideoBackend extends InMemoryVideoBackend {
  @override
  void loadSource(int sessionId, int sourceGen, String uri) {
    super.loadSource(sessionId, sourceGen, uri);
    simulatePrepared(sessionId, durationMs: 4000, width: 800, height: 600, sourceGen: sourceGen);
  }
}

void main() {
  group('NvVideoHost playback state machine', () {
    test('full lifecycle Idle -> Loading -> Ready -> Playing -> Buffering -> Paused -> Ended -> manual loop -> Failed',
        () {
      final backend = InMemoryVideoBackend();
      final sink = _RecordingVideoSink();
      final clock = _FakeTimerClock();
      final host = NvVideoHost(backend: backend, eventSink: sink, timerFactory: clock.call);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      expect(host.capabilities(s1).supported, isTrue);

      // Empty source starts in Idle with zero timers.
      final sid = host.createSession(s1, _cfg(playbackRate: 0.0, progressIntervalMs: 250));
      var snap = host.playbackState(s1, sid);
      expect(snap.state, VideoPlaybackState.idle);
      expect(snap.playbackRate, 1.0);
      expect(host.hasActiveProgressTimer(sid), isFalse);

      // setSource -> Loading -> Prepared -> Ready.
      host.setSource(s1, sid, 'FILE:///tmp/Clip.mp4');
      expect(backend.playerOf(sid)!.loadedUri, 'file:///tmp/Clip.mp4');
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.loading);

      backend.simulatePrepared(sid, durationMs: 10000, width: 1920, height: 1080);
      snap = host.playbackState(s1, sid);
      expect(snap.state, VideoPlaybackState.ready);
      expect(snap.durationMs, 10000);
      expect(snap.videoWidth, 1920);
      expect(snap.videoHeight, 1080);
      expect(host.hasActiveProgressTimer(sid), isFalse);

      // play -> Playing + progress timer active.
      host.play(s1, sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
      expect(host.hasActiveProgressTimer(sid), isTrue);
      expect(clock.activeCount, 1);

      // Buffering update + manual timer tick emits progress.
      backend.setCurrentPositionMs(sid, 1200);
      backend.simulateBufferingUpdate(sid, 50);
      clock.timers.last.fire();
      final prog = sink.events.where((e) => e.kind == 'progress').single;
      expect(prog.fields['positionMs'], 1200);
      expect(prog.fields['durationMs'], 10000);
      expect(prog.fields['bufferedMs'], 5000);

      // Buffering start cancels timer; buffering end resumes Playing and timer.
      backend.simulateBufferingStart(sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.buffering);
      expect(host.hasActiveProgressTimer(sid), isFalse);
      backend.simulateBufferingEnd(sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
      expect(host.hasActiveProgressTimer(sid), isTrue);

      // Pause stops timer and snapshots position.
      backend.setCurrentPositionMs(sid, 3400);
      host.pause(s1, sid);
      snap = host.playbackState(s1, sid);
      expect(snap.state, VideoPlaybackState.paused);
      expect(snap.positionMs, 3400);
      expect(host.hasActiveProgressTimer(sid), isFalse);

      // Resume -> Ended (non-looping) sets position to durationMs.
      host.play(s1, sid);
      backend.simulateCompletion(sid);
      snap = host.playbackState(s1, sid);
      expect(snap.state, VideoPlaybackState.ended);
      expect(snap.positionMs, 10000);

      // Calling play() from Ended when atEnd == true restarts from 0.
      host.play(s1, sid);
      expect(backend.playerOf(sid)!.seekHistoryMs.last, 0);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);

      // Manual looping emits Ended and restarts at 0 while staying Playing.
      host.setLooping(s1, sid, true);
      final endedBefore = sink.events.where((e) => e.kind == 'ended').length;
      final stateBefore = sink.events.where((e) => e.kind == 'state').length;
      backend.simulateCompletion(sid);
      expect(sink.events.where((e) => e.kind == 'ended').length, endedBefore + 1);
      expect(sink.events.where((e) => e.kind == 'state').length, stateBefore);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
      expect(backend.playerOf(sid)!.seekHistoryMs.last, 0);

      // Async error transitions to Failed; play throws INVALID_ARG, pause is no-op.
      backend.simulateError(sid, -1004, 'decode failed');
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.failed);
      expect(
        () => host.play(s1, sid),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
      host.pause(s1, sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.failed);

      // Recovery via setSource ignores stale sourceGen callbacks.
      final staleGen = backend.playerOf(sid)!.currentSourceGen;
      host.setSource(s1, sid, 'https://example.com/recovered.mp4');
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.loading);
      backend.simulateError(sid, -1, 'stale error', sourceGen: staleGen);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.loading);
      backend.simulatePrepared(sid, durationMs: 5000, width: 640, height: 360);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.ready);
    });

    test('playbackRate restores cleanly to 1.0 and seek clears atEnd without resetting to 0', () {
      final backend = InMemoryVideoBackend();
      final host = NvVideoHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(sourceUri: 'https://example.com/a.mp4', autoplay: true));
      backend.simulatePrepared(sid, durationMs: 8000, width: 1280, height: 720);

      // Change rate to 2.0 then back to 1.0: backend MUST receive 1.0 restore call!
      host.setPlaybackRate(s1, sid, 2.0);
      host.setPlaybackRate(s1, sid, 1.0);
      expect(backend.playerOf(sid)!.appliedRates, <double>[2.0, 1.0]);
      expect(host.playbackState(s1, sid).playbackRate, 1.0);

      // Volume + mute toggle.
      host.setVolume(s1, sid, 0.4);
      expect(backend.playerOf(sid)!.effectiveVolume, closeTo(0.4, 1e-6));
      host.setMuted(s1, sid, true);
      expect(backend.playerOf(sid)!.effectiveVolume, 0.0);
      host.setMuted(s1, sid, false);
      expect(backend.playerOf(sid)!.effectiveVolume, closeTo(0.4, 1e-6));

      // Completion -> Ended, then seekMs(2500) clears atEnd so play() does NOT jump to 0.
      backend.simulateCompletion(sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.ended);
      host.seekMs(s1, sid, 2500);
      backend.simulateSeekComplete(sid);
      final seekCountBeforePlay = backend.playerOf(sid)!.seekHistoryMs.length;
      host.play(s1, sid);
      expect(backend.playerOf(sid)!.seekHistoryMs.length, seekCountBeforePlay);
      expect(host.playbackState(s1, sid).positionMs, 2500);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
    });

    test('multi-view detach honors allowBackgroundAudio auto-pause rule', () {
      final backend = InMemoryVideoBackend();
      final sink = _RecordingVideoSink();
      final host = NvVideoHost(backend: backend, eventSink: sink);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(
        s1,
        _cfg(sourceUri: 'https://example.com/a.mp4', autoplay: true, allowBackgroundAudio: false),
      );
      backend.simulatePrepared(sid, durationMs: 6000, width: 1280, height: 720);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);

      final v1 = Object();
      final v2 = Object();
      expect(host.attachSessionView(sid, v1, resizeMode: NvVideoResizeMode.cover), isTrue);
      expect(host.attachSessionView(sid, v2, resizeMode: NvVideoResizeMode.contain), isTrue);
      expect(host.attachedViewCount(sid), 2);

      // Detaching v1 while v2 remains attached does NOT pause playback.
      host.detachSessionView(sid, v1);
      expect(host.attachedViewCount(sid), 1);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);

      // Detaching last view (v2) with allowBackgroundAudio == false auto-pauses.
      host.detachSessionView(sid, v2);
      expect(host.attachedViewCount(sid), 0);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.paused);

      // Re-attach, enable allowBackgroundAudio, play, detach -> stays Playing!
      host.attachSessionView(sid, v1);
      host.setAllowBackgroundAudio(s1, sid, true);
      host.play(s1, sid);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
      host.detachSessionView(sid, v1);
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.playing);
    });

    test('enforces anti-oracle NOT_FOUND ownership across surfaces and onSurfaceTeardown', () {
      final backend = InMemoryVideoBackend();
      final host = NvVideoHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final s1Stale = nvSurfaceToken(surfaceId: 1, reloadGen: 2);
      final s2 = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

      final sid1 = host.createSession(s1, _cfg(sourceUri: 'https://example.com/1.mp4'));
      final sid2 = host.createSession(s2, _cfg(sourceUri: 'https://example.com/2.mp4'));

      void expectNotFound(void Function() fn) {
        expect(
          fn,
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
        );
      }

      for (final foreign in <NvSurfaceToken>[s2, s1Stale]) {
        // Even with invalid args (javascript:, NaN, 0 rate), foreign caller gets NOT_FOUND.
        expectNotFound(() => host.setSource(foreign, sid1, 'javascript:alert(1)'));
        expectNotFound(() => host.play(foreign, sid1));
        expectNotFound(() => host.pause(foreign, sid1));
        expectNotFound(() => host.seekMs(foreign, sid1, 100));
        expectNotFound(() => host.setVolume(foreign, sid1, double.nan));
        expectNotFound(() => host.setMuted(foreign, sid1, true));
        expectNotFound(() => host.setLooping(foreign, sid1, true));
        expectNotFound(() => host.setPlaybackRate(foreign, sid1, 0.0));
        expectNotFound(() => host.setAllowBackgroundAudio(foreign, sid1, true));
        expectNotFound(() => host.setProgressIntervalMs(foreign, sid1, 100));
        expectNotFound(() => host.playbackState(foreign, sid1));
        expectNotFound(() => host.closeSession(foreign, sid1));
      }

      host.onSurfaceTeardown(s1);
      expect(host.sessionCount, 1);
      expectNotFound(() => host.playbackState(s1, sid1));
      expect(host.playbackState(s2, sid2).state, VideoPlaybackState.loading);
    });

    test('positionMs advances after replay-from-ended and manual loop even without onSeekComplete', () {
      for (final autoComplete in <bool>[true, false]) {
        final backend = InMemoryVideoBackend(autoCompleteSeek: autoComplete);
        final clock = _FakeTimerClock();
        final sink = _RecordingVideoSink();
        final host = NvVideoHost(backend: backend, eventSink: sink, timerFactory: clock.call);

        final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
        final sid = host.createSession(
          s1,
          _cfg(sourceUri: 'https://example.com/loop.mp4', autoplay: true, progressIntervalMs: 200),
        );
        backend.simulatePrepared(sid, durationMs: 10000, width: 1280, height: 720);
        backend.setCurrentPositionMs(sid, 10000);
        backend.simulateCompletion(sid);
        expect(host.playbackState(s1, sid).state, VideoPlaybackState.ended);

        // Replay from Ended -> advance position -> snapshot and timer MUST reflect advancing position.
        host.play(s1, sid);
        backend.setCurrentPositionMs(sid, 1500);
        expect(host.playbackState(s1, sid).positionMs, 1500, reason: 'autoCompleteSeek=$autoComplete');
        clock.timers.last.fire();
        expect(sink.events.where((e) => e.kind == 'progress').last.fields['positionMs'], 1500);

        // Manual loop -> advance position -> positionMs MUST NOT stall at 0.
        host.setLooping(s1, sid, true);
        backend.setCurrentPositionMs(sid, 10000);
        backend.simulateCompletion(sid);
        backend.setCurrentPositionMs(sid, 900);
        expect(host.playbackState(s1, sid).positionMs, 900, reason: 'autoCompleteSeek=$autoComplete');
        clock.timers.last.fire();
        expect(sink.events.where((e) => e.kind == 'progress').last.fields['positionMs'], 900);

        host.dispose();
      }
    });

    test('clampVideoSeekMs saturates negative high-bit u64 values instead of clamping to 0', () {
      expect(clampVideoSeekMs(-1, 10000), 10000);
      expect(clampVideoSeekMs(-1, 0), (-1) >>> 1);
      expect(clampVideoSeekMs(2500, 10000), 2500);
      expect(clampVideoSeekMs(25000, 10000), 10000);

      final backend = InMemoryVideoBackend();
      final host = NvVideoHost(backend: backend);
      addTearDown(host.dispose);
      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(sourceUri: 'https://example.com/u64.mp4'));
      backend.simulatePrepared(sid, durationMs: 10000, width: 640, height: 360);

      host.seekMs(s1, sid, -1);
      expect(host.playbackState(s1, sid).positionMs, 10000);
      expect(backend.playerOf(sid)!.seekHistoryMs.last, 10000);
    });

    test('Failed state is sticky against late callbacks of the failed source generation', () {
      final backend = InMemoryVideoBackend();
      final sink = _RecordingVideoSink();
      final host = NvVideoHost(backend: backend, eventSink: sink);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(sourceUri: 'https://example.com/bad.mp4', autoplay: true));
      final failedGen = backend.playerOf(sid)!.currentSourceGen;
      backend.simulateError(sid, -1004, 'fatal decode');
      expect(host.playbackState(s1, sid).state, VideoPlaybackState.failed);
      final eventCountAfterFail = sink.events.length;

      // Late callbacks with the failed sourceGen must all be dropped.
      backend.simulatePrepared(sid, durationMs: 5000, width: 640, height: 360, sourceGen: failedGen);
      backend.simulateCompletion(sid, sourceGen: failedGen);
      backend.simulateBufferingStart(sid, sourceGen: failedGen);
      backend.simulateVideoSizeChanged(sid, 1920, 1080, sourceGen: failedGen);
      backend.simulateError(sid, -1005, 'duplicate error', sourceGen: failedGen);

      expect(host.playbackState(s1, sid).state, VideoPlaybackState.failed);
      expect(sink.events.length, eventCountAfterFail);
    });

    test('emits Loading before synchronous onPrepared, notifies sizeObserver(0,0) on setSource, and guards backend setter',
        () {
      final backend = _SyncPreparingVideoBackend();
      final sink = _RecordingVideoSink();
      final host = NvVideoHost(backend: backend, eventSink: sink);
      addTearDown(host.dispose);

      // Idle backend replacement works.
      final fresh = _SyncPreparingVideoBackend();
      host.backend = fresh;
      expect(identical(host.backend, fresh), isTrue);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(sourceUri: 'https://example.com/sync.mp4', autoplay: true));

      // Active session blocks backend replacement.
      expect(() => host.backend = backend, throwsStateError);

      final states = sink.events
          .where((e) => e.kind == 'state')
          .map((e) => e.fields['state']! as VideoPlaybackState)
          .toList();
      expect(states, <VideoPlaybackState>[VideoPlaybackState.loading, VideoPlaybackState.playing]);

      // Attach a size observer and verify setSource resets dimensions to (0, 0) before new ready.
      final observedSizes = <(int, int)>[];
      final token = Object();
      expect(host.attachSessionView(sid, token, sizeObserver: (w, h) => observedSizes.add((w, h))), isTrue);
      expect(observedSizes, <(int, int)>[(800, 600)]);

      sink.events.clear();
      host.setSource(s1, sid, 'https://example.com/sync2.mp4');
      expect(observedSizes, <(int, int)>[(800, 600), (0, 0), (800, 600)]);
      final setSourceStates = sink.events
          .where((e) => e.kind == 'state')
          .map((e) => e.fields['state']! as VideoPlaybackState)
          .toList();
      expect(setSourceStates, <VideoPlaybackState>[VideoPlaybackState.loading, VideoPlaybackState.playing]);

      host.dispose();
      expect(() => host.backend = backend, throwsStateError);
    });
  });
}
