import 'package:nativeview_video_dart/web.dart';

import 'presets.dart';

/// One wire-verified video event entry shown in the showcase event log.
final class VideoEventLogEntry {
  const VideoEventLogEntry({
    required this.id,
    required this.kind,
    required this.summary,
  });

  final int id;
  final String kind;
  final String summary;
}

/// Mutable state for one active video playback session inside the web-safe Flutter showcase.
final class ShowcaseSession {
  ShowcaseSession({
    required this.sessionId,
    required this.sourceUri,
    required this.autoplay,
    required this.volume,
    required this.muted,
    required this.looping,
    required this.playbackRate,
    required this.allowBackgroundAudio,
    required this.resizeMode,
    required this.state,
  });

  final int sessionId;
  String sourceUri;
  bool autoplay;
  double volume;
  bool muted;
  bool looping;
  double playbackRate;
  bool allowBackgroundAudio;
  int resizeMode;
  VideoPlaybackState state;

  int sourceGeneration = 0;
  bool prepared = false;
  bool pendingPlay = false;
  bool atEnd = false;
  int positionMs = 0;
  int durationMs = 0;
  int bufferedMs = 0;
  int videoWidth = 0;
  int videoHeight = 0;

  double get effectiveVolume => muted ? 0.0 : volume;

  void resetForSource(String validatedUri) {
    sourceGeneration += 1;
    sourceUri = validatedUri;
    prepared = false;
    atEnd = false;
    pendingPlay = autoplay;
    positionMs = 0;
    durationMs = 0;
    bufferedMs = 0;
    videoWidth = 0;
    videoHeight = 0;
    state = VideoPlaybackState.loading;
  }

  VideoPlaybackState applyPrepared(int rawDurationMs, int rawWidth, int rawHeight) {
    prepared = true;
    atEnd = false;
    durationMs = rawDurationMs < 0 ? 0 : rawDurationMs;
    videoWidth = rawWidth < 0 ? 0 : rawWidth;
    videoHeight = rawHeight < 0 ? 0 : rawHeight;
    final nextState = pendingPlay ? VideoPlaybackState.playing : VideoPlaybackState.ready;
    pendingPlay = false;
    state = nextState;
    return nextState;
  }

  void applyFailed() {
    sourceGeneration += 1;
    prepared = false;
    pendingPlay = false;
    atEnd = false;
    state = VideoPlaybackState.failed;
  }

  VideoPlaybackSnapshot snapshot() => VideoPlaybackSnapshot(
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

/// Validates URI, volume, and playback rate against [NvVideoUriPolicy] and builds a [ShowcaseSession].
ShowcaseSession buildValidatedShowcaseSession({
  required int sessionId,
  required String uri,
  required NvMediaUriSchemePolicy schemePolicy,
  required double volumeDraft,
  required int fitMode,
  required bool autoplay,
  required bool muted,
  required bool looping,
}) {
  final config = VideoPlayerConfig(
    sourceUri: uri,
    autoplay: autoplay,
    muted: muted,
    looping: looping,
    allowBackgroundAudio: false,
    volume: volumeDraft,
    playbackRate: 1.0,
    progressIntervalMs: 0,
  );
  final validatedUri = config.sourceUri.isEmpty
      ? ''
      : NvVideoUriPolicy.validateMediaUri(config.sourceUri, policy: schemePolicy);
  final volume = NvVideoUriPolicy.validateVolume(config.volume);
  final rate = NvVideoUriPolicy.validatePlaybackRate(
    config.playbackRate == 0.0 ? 1.0 : config.playbackRate,
  );
  return ShowcaseSession(
    sessionId: sessionId,
    sourceUri: validatedUri,
    autoplay: config.autoplay,
    volume: volume,
    muted: config.muted,
    looping: config.looping,
    playbackRate: rate,
    allowBackgroundAudio: config.allowBackgroundAudio,
    resizeMode: fitMode,
    state: validatedUri.isEmpty ? VideoPlaybackState.idle : VideoPlaybackState.loading,
  );
}

/// Round-trips a `ready` event through its generated wire codec and formats a log entry.
VideoEventLogEntry decodeReadyLogEntry(
  int id, {
  required int sessionId,
  required int durationMs,
  required int width,
  required int height,
}) {
  final wire = VideoReadyEvent(
    sessionId: sessionId,
    durationMs: durationMs,
    width: width,
    height: height,
  ).encodeWire();
  final ev = VideoReadyEvent.decodeWire(wire);
  return VideoEventLogEntry(
    id: id,
    kind: 'ready',
    summary:
        'session #${ev.sessionId} ready (${formatDurationMs(ev.durationMs)}, ${ev.width}x${ev.height})',
  );
}

/// Round-trips a `stateChanged` event through its generated wire codec and formats a log entry.
VideoEventLogEntry decodeStateChangedLogEntry(
  int id, {
  required int sessionId,
  required VideoPlaybackState state,
}) {
  final wire = VideoStateChangedEvent(sessionId: sessionId, state: state).encodeWire();
  final ev = VideoStateChangedEvent.decodeWire(wire);
  return VideoEventLogEntry(
    id: id,
    kind: 'stateChanged',
    summary: 'session #${ev.sessionId} -> ${formatPlaybackState(ev.state)}',
  );
}

/// Round-trips a `progress` event through its generated wire codec and formats a log entry.
VideoEventLogEntry decodeProgressLogEntry(
  int id, {
  required int sessionId,
  required int positionMs,
  required int durationMs,
  required int bufferedMs,
}) {
  final wire = VideoProgressEvent(
    sessionId: sessionId,
    positionMs: positionMs,
    durationMs: durationMs,
    bufferedMs: bufferedMs,
  ).encodeWire();
  final ev = VideoProgressEvent.decodeWire(wire);
  return VideoEventLogEntry(
    id: id,
    kind: 'progress',
    summary:
        'session #${ev.sessionId} pos=${formatDurationMs(ev.positionMs)} / ${formatDurationMs(ev.durationMs)} (buf ${formatDurationMs(ev.bufferedMs)})',
  );
}

/// Round-trips an `ended` event through its generated wire codec and formats a log entry.
VideoEventLogEntry decodeEndedLogEntry(int id, {required int sessionId}) {
  final wire = VideoEndedEvent(sessionId: sessionId).encodeWire();
  final ev = VideoEndedEvent.decodeWire(wire);
  return VideoEventLogEntry(
    id: id,
    kind: 'ended',
    summary: 'session #${ev.sessionId} ended',
  );
}

/// Round-trips an `error` event through its generated wire codec and formats a log entry.
VideoEventLogEntry decodeErrorLogEntry(
  int id, {
  required int sessionId,
  required int code,
  required String message,
}) {
  final wire = VideoErrorEvent(sessionId: sessionId, code: code, message: message).encodeWire();
  final ev = VideoErrorEvent.decodeWire(wire);
  return VideoEventLogEntry(
    id: id,
    kind: 'error',
    summary: 'session #${ev.sessionId} error(${ev.code}): ${ev.message}',
  );
}

/// Executes a single contract rejection probe against [NvVideoUriPolicy] without side effects.
void executeVideoValidationProbe(
  VideoValidationProbe probe,
  NvMediaUriSchemePolicy schemePolicy,
) {
  switch (probe) {
    case VideoValidationProbe.javascriptScheme:
      NvVideoUriPolicy.validateMediaUri('javascript:alert(1)', policy: schemePolicy);
    case VideoValidationProbe.dataScheme:
      NvVideoUriPolicy.validateMediaUri('data:video/mp4;base64,AAAA', policy: schemePolicy);
    case VideoValidationProbe.embeddedNulUri:
      NvVideoUriPolicy.validateMediaUri(
        'https://example.com/bad\u0000clip.mp4',
        policy: schemePolicy,
      );
    case VideoValidationProbe.missingAuthority:
      NvVideoUriPolicy.validateMediaUri('https:///no-host.mp4', policy: schemePolicy);
    case VideoValidationProbe.zeroRate:
      NvVideoUriPolicy.validatePlaybackRate(0.0);
    case VideoValidationProbe.negativeRate:
      NvVideoUriPolicy.validatePlaybackRate(-1.0);
    case VideoValidationProbe.nonFiniteVolume:
      NvVideoUriPolicy.validateVolume(double.nan);
  }
}
