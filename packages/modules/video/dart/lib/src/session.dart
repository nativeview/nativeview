/// Per-session video playback state machine mirroring Android `ManagedSession` and Apple
/// `NvVideoAppleSession` (generation-fenced loads, playback-rate restoration to 1.0, seek
/// clearing `atEnd`, manual loop emitting `Ended`, multi-view detach + `allowBackgroundAudio`
/// auto-pause, and zero-idle progress timers).
library;

import 'package:nativeview_host/ffi.dart';

import 'nv_video_tables.generated.dart';
import 'platform_backend.dart';
import 'uri_policy.dart';
import 'video_hybrid.generated.dart';

final class VideoViewAttachment {
  VideoViewAttachment(this.key, this.sizeObserver);

  final Object key;
  final NvVideoSizeObserver? sizeObserver;
}

/// Emitter interface implemented by [NvVideoHost] so [NvManagedVideoSession] stays decoupled
/// from Direct-FFI sink plumbing.
abstract interface class VideoSessionEventEmitter {
  void emitReady(NvManagedVideoSession session, int durationMs, int width, int height);
  void emitStateChanged(NvManagedVideoSession session, VideoPlaybackState state);
  void emitProgress(
    NvManagedVideoSession session,
    int positionMs,
    int durationMs,
    int bufferedMs,
  );
  void emitEnded(NvManagedVideoSession session);
  void emitError(NvManagedVideoSession session, int code, String message);
}

/// Mutable state machine of one live video playback session.
final class NvManagedVideoSession {
  NvManagedVideoSession({
    required this.sessionId,
    required this.ownerSurfaceId,
    required this.ownerReloadGen,
    required this.backend,
    required this.emitter,
    required this.timerFactory,
    required this.sourceUri,
    required this.autoplay,
    required this.volume,
    required this.muted,
    required this.looping,
    required this.playbackRate,
    required this.allowBackgroundAudio,
    required this.progressIntervalMs,
    required this.state,
  });

  final int sessionId;
  final int ownerSurfaceId;
  final int ownerReloadGen;
  final NvVideoPlatformBackend backend;
  final VideoSessionEventEmitter emitter;
  final NvVideoTimerFactory timerFactory;

  String sourceUri;
  bool autoplay;
  double volume;
  bool muted;
  bool looping;
  double playbackRate;
  bool allowBackgroundAudio;
  int progressIntervalMs;
  VideoPlaybackState state;

  bool prepared = false;
  bool pendingPlay = false;
  bool atEnd = false;
  int? pendingSeekOnPrepareMs;
  int? pendingSeekPositionMs;
  double appliedPlaybackRate = 1.0;
  int resizeMode = NvVideoResizeMode.contain;
  int positionMs = 0;
  int durationMs = 0;
  int bufferedMs = 0;
  int videoWidth = 0;
  int videoHeight = 0;
  bool released = false;
  int sourceGeneration = 0;
  int progressTimerGeneration = 0;
  NvVideoTimerHandle? _progressTimer;
  final List<VideoViewAttachment> attachments = <VideoViewAttachment>[];

  NvSurfaceToken get ownerToken =>
      nvSurfaceToken(surfaceId: ownerSurfaceId, reloadGen: ownerReloadGen);

  bool get hasActiveProgressTimer => !released && _progressTimer != null;

  double get effectiveVolume => muted ? 0.0 : volume;

  bool isLiveSource(int gen) => !released && sourceGeneration == gen;

  bool matchesSurface(NvSurfaceToken caller) =>
      nvVideoSurfaceMatches(ownerSurfaceId, ownerReloadGen, caller);

  void applyAudio() {
    backend.setVolume(sessionId, effectiveVolume);
  }

  void applyRateIfNeeded() {
    if (appliedPlaybackRate != playbackRate) {
      if (backend.setPlaybackRate(sessionId, playbackRate)) {
        appliedPlaybackRate = playbackRate;
      }
    }
  }

  void applyResizeMode() {
    if (sourceUri.isNotEmpty || prepared) {
      backend.setResizeMode(sessionId, resizeMode);
    }
  }

  void cancelProgressTimer() {
    progressTimerGeneration++;
    _progressTimer?.cancel();
    _progressTimer = null;
  }

  void syncProgressTimer() {
    cancelProgressTimer();
    if (released || progressIntervalMs <= 0 || state != VideoPlaybackState.playing) return;
    final gen = progressTimerGeneration;
    _progressTimer = timerFactory(Duration(milliseconds: progressIntervalMs), () {
      if (released ||
          progressTimerGeneration != gen ||
          state != VideoPlaybackState.playing ||
          progressIntervalMs <= 0) {
        return;
      }
      final pos = (prepared && pendingSeekPositionMs == null)
          ? backend.currentPositionMs(sessionId)
          : positionMs;
      positionMs = pos < 0 ? 0 : pos;
      final dur = durationMs > 0 ? durationMs : backend.durationMs(sessionId);
      if (dur > 0) durationMs = dur;
      emitter.emitProgress(this, positionMs, durationMs, bufferedMs);
    });
  }

  /// Attempts to load [validatedUri] for [gen], returning an error message if synchronous loading throws.
  String? loadValidatedSource(String validatedUri, int gen) {
    try {
      applyResizeMode();
      backend.loadSource(
        sessionId,
        gen,
        NvVideoUriPolicy.normalizeSchemeForPlatform(validatedUri),
      );
      return null;
    } on Object catch (err) {
      if (!isLiveSource(gen)) return null;
      cancelProgressTimer();
      prepared = false;
      pendingPlay = false;
      atEnd = false;
      pendingSeekOnPrepareMs = null;
      pendingSeekPositionMs = null;
      state = VideoPlaybackState.failed;
      return '$err';
    }
  }

  /// Pauses playback and returns `true` when [state] transitioned to [VideoPlaybackState.paused].
  bool pausePlayback() {
    pendingPlay = false;
    cancelProgressTimer();
    if (prepared && pendingSeekOnPrepareMs == null && pendingSeekPositionMs == null) {
      final livePos = backend.currentPositionMs(sessionId);
      positionMs = livePos < 0 ? 0 : livePos;
    }
    final changed = state != VideoPlaybackState.paused;
    state = VideoPlaybackState.paused;
    if (prepared) {
      backend.pause(sessionId);
    }
    return changed;
  }

  /// Auto-pauses if no views remain attached and `!allowBackgroundAudio`.
  bool maybeAutoPauseOnNoViews() {
    if (attachments.isNotEmpty || allowBackgroundAudio) return false;
    if (state == VideoPlaybackState.playing || state == VideoPlaybackState.buffering) {
      return pausePlayback();
    }
    if (pendingPlay) {
      pendingPlay = false;
    }
    return false;
  }

  VideoPlaybackSnapshot snapshot() {
    if (prepared &&
        pendingSeekOnPrepareMs == null &&
        pendingSeekPositionMs == null &&
        state == VideoPlaybackState.playing) {
      final livePos = backend.currentPositionMs(sessionId);
      positionMs = livePos < 0 ? 0 : livePos;
    }
    return VideoPlaybackSnapshot(
      positionMs: positionMs,
      durationMs: durationMs,
      bufferedMs: bufferedMs,
      volume: volume,
      playbackRate: playbackRate,
      videoWidth: videoWidth,
      videoHeight: videoHeight,
      state: state,
      muted: muted,
      looping: looping,
      allowBackgroundAudio: allowBackgroundAudio,
      reserved: 0,
    );
  }

  void handlePrepared(int gen, int rawDurationMs, int rawWidth, int rawHeight) {
    if (!isLiveSource(gen)) return;
    final normDur = rawDurationMs < 0 ? 0 : rawDurationMs;
    final normW = rawWidth < 0 ? 0 : rawWidth;
    final normH = rawHeight < 0 ? 0 : rawHeight;
    prepared = true;
    atEnd = false;
    durationMs = normDur;
    videoWidth = normW;
    videoHeight = normH;
    final pendingSeek = pendingSeekOnPrepareMs;
    pendingSeekOnPrepareMs = null;
    applyAudio();
    applyResizeMode();
    if (pendingSeek != null) {
      final clamped = normDur > 0 && pendingSeek > normDur ? normDur : pendingSeek;
      positionMs = clamped;
      pendingSeekPositionMs = clamped;
      backend.seekTo(sessionId, clamped);
    }
    final shouldStart = pendingPlay;
    pendingPlay = false;
    final nextState = shouldStart ? VideoPlaybackState.playing : VideoPlaybackState.ready;
    state = nextState;
    if (shouldStart) {
      backend.start(sessionId);
      applyRateIfNeeded();
      syncProgressTimer();
    } else {
      cancelProgressTimer();
    }
    if (normW > 0 && normH > 0) {
      _notifyVideoSize(normW, normH);
    }
    emitter.emitReady(this, normDur, normW, normH);
    emitter.emitStateChanged(this, nextState);
  }

  void handleCompletion(int gen) {
    if (!isLiveSource(gen)) return;
    if (looping) {
      positionMs = 0;
      atEnd = false;
      pendingSeekPositionMs = 0;
      state = VideoPlaybackState.playing;
      backend.seekTo(sessionId, 0);
      backend.start(sessionId);
      applyRateIfNeeded();
      syncProgressTimer();
      emitter.emitEnded(this);
      return;
    }
    cancelProgressTimer();
    atEnd = true;
    pendingSeekPositionMs = null;
    state = VideoPlaybackState.ended;
    if (durationMs > 0) positionMs = durationMs;
    emitter.emitEnded(this);
    emitter.emitStateChanged(this, VideoPlaybackState.ended);
  }

  void handleBufferingStart(int gen) {
    if (!isLiveSource(gen) || state != VideoPlaybackState.playing) return;
    cancelProgressTimer();
    state = VideoPlaybackState.buffering;
    emitter.emitStateChanged(this, VideoPlaybackState.buffering);
  }

  void handleBufferingEnd(int gen) {
    if (!isLiveSource(gen) || state != VideoPlaybackState.buffering) return;
    state = VideoPlaybackState.playing;
    applyRateIfNeeded();
    syncProgressTimer();
    emitter.emitStateChanged(this, VideoPlaybackState.playing);
  }

  void handleBufferingUpdate(int gen, int percent) {
    if (!isLiveSource(gen)) return;
    final pct = percent.clamp(0, 100);
    final dur = durationMs > 0 ? durationMs : backend.durationMs(sessionId);
    if (dur > 0) {
      durationMs = dur;
      bufferedMs = (dur * pct) ~/ 100;
    }
  }

  void handleSeekComplete(int gen) {
    if (!isLiveSource(gen)) return;
    pendingSeekPositionMs = null;
  }

  void handleVideoSizeChanged(int gen, int width, int height) {
    if (!isLiveSource(gen)) return;
    final normW = width < 0 ? 0 : width;
    final normH = height < 0 ? 0 : height;
    videoWidth = normW;
    videoHeight = normH;
    if (normW > 0 && normH > 0) {
      _notifyVideoSize(normW, normH);
    }
  }

  void handleError(int gen, int code, String message) {
    if (!isLiveSource(gen)) return;
    cancelProgressTimer();
    prepared = false;
    pendingPlay = false;
    atEnd = false;
    pendingSeekOnPrepareMs = null;
    pendingSeekPositionMs = null;
    state = VideoPlaybackState.failed;
    emitter.emitError(this, code, message.isNotEmpty ? message : 'Video playback failed');
    emitter.emitStateChanged(this, VideoPlaybackState.failed);
  }

  void release() {
    if (released) return;
    released = true;
    cancelProgressTimer();
    final attached = attachments.toList(growable: false);
    attachments.clear();
    for (final a in attached) {
      backend.detachView(sessionId, a.key);
    }
    backend.releasePlayer(sessionId);
  }

  void _notifyVideoSize(int w, int h) {
    final copy = attachments.toList(growable: false);
    for (final a in copy) {
      a.sizeObserver?.call(w, h);
    }
  }
}

/// Clamps seek position [rawPositionMs] to `>= 0` and `<= durationMs` (when `durationMs > 0`).
int clampVideoSeekMs(int rawPositionMs, int durationMs) {
  final nonNeg = rawPositionMs < 0 ? 0 : rawPositionMs;
  return (durationMs > 0 && nonNeg > durationMs) ? durationMs : nonNeg;
}

/// Normalizes a raw `NvVideoResizeMode` integer into a valid enum constant (defaulting to `contain`).
int normalizeVideoResizeMode(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.contain ||
      NvVideoResizeMode.cover ||
      NvVideoResizeMode.fill =>
        fitMode,
      _ => NvVideoResizeMode.contain,
    };
