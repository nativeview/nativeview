import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_flutter/web.dart';

import 'presets.dart';
import 'session.dart';

export 'session.dart' show VideoEventLogEntry;

/// Web-safe (zero `dart:ffi`) [ChangeNotifier] driving the Flutter video showcase over
/// [NvVideoPlatformBackend] ([ShowcaseMemoryVideoBackend] or [FlutterVideoChannelBackend]),
/// enforcing single-source [NvVideoUriPolicy] and wire-encoding/decoding all 5 video events.
final class VideoShowcaseController extends ChangeNotifier implements NvVideoPlatformCallbacks {
  VideoShowcaseController({
    VideoDriverMode initialMode = VideoDriverMode.inMemory,
    ShowcaseMemoryVideoBackend? memoryBackend,
    FlutterVideoChannelBackend? channelBackend,
    NvMediaUriSchemePolicy? schemePolicy,
  })  : _mode = initialMode,
        _memoryBackend = memoryBackend ?? ShowcaseMemoryVideoBackend(),
        _channelBackend = channelBackend ?? FlutterVideoChannelBackend(),
        schemePolicy = schemePolicy ??
            (kIsWeb ? NvMediaUriSchemePolicy.web : NvMediaUriSchemePolicy.native) {
    _attachActiveBackend();
    _capabilities = _activeBackend.capabilities();
  }

  static const int demoSeekTargetMs = 15000;
  static const int _maxEventEntries = 80;

  final NvMediaUriSchemePolicy schemePolicy;
  final ShowcaseMemoryVideoBackend _memoryBackend;
  final FlutterVideoChannelBackend _channelBackend;

  VideoDriverMode _mode;
  VideoCapabilities? _capabilities;
  ShowcaseSession? _session;
  int _nextSessionId = 1;
  int _capabilitiesRequestGen = 0;
  int _fitMode = NvVideoResizeMode.contain;
  bool _showControls = true;
  double _volumeDraft = 0.75;
  String _lastOperation = 'Ready';
  String? _lastError;
  int _nextEventId = 1;
  final List<VideoEventLogEntry> _eventLog = <VideoEventLogEntry>[];
  bool _disposed = false;

  NvVideoPlatformBackend get _activeBackend =>
      _mode == VideoDriverMode.inMemory ? _memoryBackend : _channelBackend;

  VideoDriverMode get driverMode => _mode;
  ShowcaseMemoryVideoBackend get memoryBackend => _memoryBackend;
  VideoCapabilities? get capabilities => _capabilities;
  int get sessionId => _session?.sessionId ?? 0;
  String get activeSource => _session?.sourceUri ?? '';
  int get fitMode => _fitMode;
  bool get showControls => _showControls;
  double get volumeDraft => _volumeDraft;
  VideoPlaybackSnapshot? get snapshot => _session?.snapshot();
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;
  List<VideoEventLogEntry> get eventLog => List<VideoEventLogEntry>.unmodifiable(_eventLog);

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  void _attachActiveBackend() {
    _activeBackend.attachCallbacks(this);
    if (_mode == VideoDriverMode.methodChannel) {
      _channelBackend.onPositionUpdate = _onChannelPositionUpdate;
    }
  }

  void _detachActiveBackend() {
    if (_mode == VideoDriverMode.methodChannel) {
      _channelBackend.onPositionUpdate = null;
    }
    _activeBackend.attachCallbacks(null);
  }

  void _onChannelPositionUpdate(int sessionId, int positionMs, int? durationMs) {
    if (_disposed || _mode != VideoDriverMode.methodChannel) return;
    final s = _session;
    if (s == null || s.sessionId != sessionId || s.state == VideoPlaybackState.failed) return;
    s.positionMs = positionMs < 0 ? 0 : positionMs;
    if (durationMs != null && durationMs > 0) {
      s.durationMs = durationMs;
    }
    _notify();
  }

  /// Switches between [ShowcaseMemoryVideoBackend] and [FlutterVideoChannelBackend].
  Future<void> switchDriverMode(VideoDriverMode nextMode) async {
    if (nextMode == _mode) return;
    if (_session != null) {
      _activeBackend.releasePlayer(_session!.sessionId);
      _session = null;
    }
    _detachActiveBackend();
    _mode = nextMode;
    _attachActiveBackend();
    _capabilities = _activeBackend.capabilities();
    _lastError = null;
    _lastOperation = 'Switched to ${nextMode.label}';
    _notify();
    await queryCapabilities();
  }

  /// Queries capabilities on the active backend (refreshing over MethodChannel when active).
  Future<void> queryCapabilities() async {
    final requestGen = ++_capabilitiesRequestGen;
    final targetMode = _mode;
    try {
      if (targetMode == VideoDriverMode.methodChannel) {
        await _channelBackend.refreshCapabilities();
      }
      if (_disposed || _capabilitiesRequestGen != requestGen || _mode != targetMode) return;
      _capabilities = _activeBackend.capabilities();
      _lastError = null;
      _lastOperation = 'Queried Capabilities';
    } on Object catch (err) {
      if (_disposed || _capabilitiesRequestGen != requestGen || _mode != targetMode) return;
      _capabilities = _activeBackend.capabilities();
      _lastError = formatVideoError(err);
      _lastOperation = 'Capabilities Failed';
    }
    _notify();
  }

  /// Creates a new video session validated against [NvVideoUriPolicy].
  /// Validates before replacing any active session so errors never disturb prior state.
  void createSession(
    String uri, {
    bool autoplay = false,
    bool muted = false,
    bool looping = false,
  }) {
    try {
      final config = VideoPlayerConfig(
        sourceUri: uri,
        autoplay: autoplay,
        muted: muted,
        looping: looping,
        allowBackgroundAudio: false,
        volume: _volumeDraft,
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

      final sid = _nextSessionId++;
      final created = ShowcaseSession(
        sessionId: sid,
        sourceUri: validatedUri,
        autoplay: config.autoplay,
        volume: volume,
        muted: config.muted,
        looping: config.looping,
        playbackRate: rate,
        allowBackgroundAudio: config.allowBackgroundAudio,
        resizeMode: _fitMode,
        state: validatedUri.isEmpty ? VideoPlaybackState.idle : VideoPlaybackState.loading,
      );

      final previous = _session;
      _activeBackend.createPlayer(sid);
      _session = created;
      if (previous != null) {
        _activeBackend.releasePlayer(previous.sessionId);
      }

      created.pendingPlay = validatedUri.isNotEmpty && config.autoplay;
      _activeBackend.setVolume(sid, created.effectiveVolume);
      _activeBackend.setResizeMode(sid, _fitMode);
      _activeBackend.setViewPresentation(
        sid,
        controls: _showControls,
        posterUri: '',
        sampling: NvImageSampling.auto,
      );

      if (validatedUri.isNotEmpty) {
        _logState(sid, VideoPlaybackState.loading);
        _activeBackend.loadSource(
          sid,
          created.sourceGeneration,
          NvVideoUriPolicy.normalizeSchemeForPlatform(validatedUri),
        );
      }
      _lastError = null;
      _lastOperation = 'Created Session #$sid';
    } on Object catch (err) {
      _lastError = formatVideoError(err);
      _lastOperation = 'Create Session Rejected';
    }
    _notify();
  }

  /// Replaces the active session's media URI via [NvVideoUriPolicy.validateMediaUri].
  void setSource(String uri) {
    final s = _session;
    if (s == null) {
      createSession(uri);
      return;
    }
    try {
      final validated = NvVideoUriPolicy.validateMediaUri(uri, policy: schemePolicy);
      s.resetForSource(validated);
      _activeBackend.resetPlayer(s.sessionId);
      _activeBackend.setVolume(s.sessionId, s.effectiveVolume);
      _activeBackend.setResizeMode(s.sessionId, _fitMode);
      _logState(s.sessionId, VideoPlaybackState.loading);
      _activeBackend.loadSource(
        s.sessionId,
        s.sourceGeneration,
        NvVideoUriPolicy.normalizeSchemeForPlatform(validated),
      );
      _lastError = null;
      _lastOperation = 'Updated Source';
    } on Object catch (err) {
      _lastError = formatVideoError(err);
      _lastOperation = 'Set Source Rejected';
    }
    _notify();
  }

  /// Starts or resumes playback on the active session.
  void play() {
    final s = _requireSession('Play');
    if (s == null) return;
    try {
      if (s.state == VideoPlaybackState.failed) {
        throw DirectException(ModStatus.invalidArg.code, 'session ${s.sessionId} is in FAILED state');
      }
      if (!s.prepared) {
        s.pendingPlay = true;
        _lastError = null;
        _lastOperation = 'Play Queued';
        _notify();
        return;
      }
      if (s.state == VideoPlaybackState.ended && s.atEnd) {
        s.positionMs = 0;
        _activeBackend.seekTo(s.sessionId, 0);
      }
      s.atEnd = false;
      s.pendingPlay = false;
      final changed = s.state != VideoPlaybackState.playing;
      s.state = VideoPlaybackState.playing;
      _activeBackend.start(s.sessionId);
      _activeBackend.setPlaybackRate(s.sessionId, s.playbackRate);
      if (changed) _logState(s.sessionId, VideoPlaybackState.playing);
      _lastError = null;
      _lastOperation = 'Playing';
    } on Object catch (err) {
      _lastError = formatVideoError(err);
      _lastOperation = 'Play Rejected';
    }
    _notify();
  }

  /// Pauses playback on the active session.
  void pause() {
    final s = _requireSession('Pause');
    if (s == null) return;
    if (s.state == VideoPlaybackState.failed) {
      _lastOperation = 'Pause Ignored (Failed)';
      _notify();
      return;
    }
    s.pendingPlay = false;
    final changed = s.state != VideoPlaybackState.paused;
    s.state = VideoPlaybackState.paused;
    if (s.prepared) {
      _activeBackend.pause(s.sessionId);
    }
    if (changed) _logState(s.sessionId, VideoPlaybackState.paused);
    _lastError = null;
    _lastOperation = 'Paused';
    _notify();
  }

  /// Seeks the active session to [positionMs].
  void seekMs(int positionMs) {
    final s = _requireSession('Seek');
    if (s == null) return;
    final clamped = positionMs < 0
        ? 0
        : (s.durationMs > 0 && positionMs > s.durationMs ? s.durationMs : positionMs);
    s.positionMs = clamped;
    s.atEnd = false;
    if (s.prepared) {
      _activeBackend.seekTo(s.sessionId, clamped);
    }
    _appendEntry(
      decodeProgressLogEntry(
        _nextEventId++,
        sessionId: s.sessionId,
        positionMs: clamped,
        durationMs: s.durationMs,
        bufferedMs: s.bufferedMs,
      ),
    );
    _lastError = null;
    _lastOperation = 'Seeked to ${formatDurationMs(clamped)}';
    _notify();
  }

  /// Sets linear audio volume (`0.0..=1.0`), rejecting `NaN` and infinities.
  void setVolume(double volume) {
    final s = _requireSession('Set Volume');
    if (s == null) return;
    try {
      final validated = NvVideoUriPolicy.validateVolume(volume);
      s.volume = validated;
      _volumeDraft = validated;
      _activeBackend.setVolume(s.sessionId, s.effectiveVolume);
      _lastError = null;
      _lastOperation = 'Volume ${(validated * 100).round()}%';
    } on Object catch (err) {
      _lastError = formatVideoError(err);
      _lastOperation = 'Set Volume Rejected';
    }
    _notify();
  }

  /// Updates mute state on the active session.
  void setMuted(bool muted) {
    final s = _requireSession('Set Muted');
    if (s == null) return;
    s.muted = muted;
    _activeBackend.setVolume(s.sessionId, s.effectiveVolume);
    _lastError = null;
    _lastOperation = muted ? 'Muted' : 'Unmuted';
    _notify();
  }

  /// Updates looping state on the active session.
  void setLooping(bool looping) {
    final s = _requireSession('Set Looping');
    if (s == null) return;
    s.looping = looping;
    _lastError = null;
    _lastOperation = looping ? 'Looping Enabled' : 'Looping Disabled';
    _notify();
  }

  /// Sets playback speed multiplier validated against [NvVideoUriPolicy.validatePlaybackRate].
  void setPlaybackRate(double rate) {
    final s = _requireSession('Set Playback Rate');
    if (s == null) return;
    try {
      final validated = NvVideoUriPolicy.validatePlaybackRate(rate);
      s.playbackRate = validated;
      if (s.prepared && s.state == VideoPlaybackState.playing) {
        _activeBackend.setPlaybackRate(s.sessionId, validated);
      }
      _lastError = null;
      _lastOperation = 'Rate ${validated}x';
    } on Object catch (err) {
      _lastError = formatVideoError(err);
      _lastOperation = 'Set Playback Rate Rejected';
    }
    _notify();
  }

  /// Updates background audio continuation policy on the active session.
  void setAllowBackgroundAudio(bool allow) {
    final s = _requireSession('Set Background Audio');
    if (s == null) return;
    s.allowBackgroundAudio = allow;
    _lastError = null;
    _lastOperation = allow ? 'Background Audio Enabled' : 'Background Audio Disabled';
    _notify();
  }

  /// Updates presentation resize mode (`contain` / `cover` / `fill`).
  void setFitMode(int fitMode) {
    final norm = normalizeVideoResizeMode(fitMode);
    _fitMode = norm;
    final s = _session;
    if (s != null) {
      s.resizeMode = norm;
      _activeBackend.setResizeMode(s.sessionId, norm);
    }
    _lastOperation = 'Fit: ${videoResizeModeLabel(norm)}';
    _notify();
  }

  /// Updates native transport controls hint.
  void setShowControls(bool show) {
    _showControls = show;
    final s = _session;
    if (s != null) {
      _activeBackend.setViewPresentation(
        s.sessionId,
        controls: show,
        posterUri: '',
        sampling: NvImageSampling.auto,
      );
    }
    _lastOperation = show ? 'Controls Enabled' : 'Controls Hidden';
    _notify();
  }

  /// Refreshes the snapshot from the active backend.
  void refreshPlaybackState() {
    final s = _requireSession('Playback State');
    if (s == null) return;
    if (s.prepared) {
      final pos = _activeBackend.currentPositionMs(s.sessionId);
      if (pos >= 0) s.positionMs = pos;
      final dur = _activeBackend.durationMs(s.sessionId);
      if (dur > 0) s.durationMs = dur;
    }
    _lastError = null;
    _lastOperation = 'Refreshed Playback State';
    _notify();
  }

  /// Closes the active playback session cleanly.
  void closeSession() {
    final s = _requireSession('Close Session');
    if (s == null) return;
    final sid = s.sessionId;
    _session = null;
    _activeBackend.releasePlayer(sid);
    _lastError = null;
    _lastOperation = 'Closed Session #$sid';
    _notify();
  }

  /// Runs a contract validation probe exercising [NvVideoUriPolicy] without disturbing prior state.
  void runValidationProbe(VideoValidationProbe probe) {
    try {
      executeVideoValidationProbe(probe, schemePolicy);
      _lastError = 'Unexpectedly accepted ${probe.label}';
      _lastOperation = 'Probe ${probe.label}';
    } on Object catch (err) {
      _lastError = '${probe.label}: ${formatVideoError(err)}';
      _lastOperation = 'Rejected ${probe.label}';
    }
    _notify();
  }

  /// Simulates periodic progress on the in-memory backend and emits a wire-verified `progress` event.
  void simulateProgress() {
    if (_mode != VideoDriverMode.inMemory) return;
    final s = _requireSession('Simulate Progress');
    if (s == null) return;
    final dur = s.durationMs > 0 ? s.durationMs : _memoryBackend.defaultDurationMs;
    final nextPos = (s.positionMs + 10000).clamp(0, dur);
    final nextBuf = (nextPos + 20000).clamp(0, dur);
    s.durationMs = dur;
    s.positionMs = nextPos;
    s.bufferedMs = nextBuf;
    _memoryBackend.setCurrentPositionMs(s.sessionId, nextPos);
    _appendEntry(
      decodeProgressLogEntry(
        _nextEventId++,
        sessionId: s.sessionId,
        positionMs: nextPos,
        durationMs: dur,
        bufferedMs: nextBuf,
      ),
    );
    _lastError = null;
    _lastOperation = 'Simulated Progress';
    _notify();
  }

  /// Simulates end-of-item completion on the in-memory backend.
  void simulateEnded() {
    if (_mode != VideoDriverMode.inMemory) return;
    final s = _requireSession('Simulate Ended');
    if (s == null) return;
    _memoryBackend.simulateCompletion(s.sessionId);
    _lastOperation = 'Simulated Ended';
    _notify();
  }

  /// Simulates a media decode error on the in-memory backend.
  void simulateError() {
    if (_mode != VideoDriverMode.inMemory) return;
    final s = _requireSession('Simulate Error');
    if (s == null) return;
    _memoryBackend.simulateError(s.sessionId, ModStatus.ioError.code, 'Simulated decoder failure');
    _lastOperation = 'Simulated Error';
    _notify();
  }

  /// Clears the decoded event log.
  void clearEventLog() {
    _eventLog.clear();
    _lastOperation = 'Cleared Event Log';
    _notify();
  }

  ShowcaseSession? _requireSession(String action) {
    final s = _session;
    if (s == null) {
      _lastError = '$action: Error (${ModStatus.notFound.code}): no active video session';
      _lastOperation = '$action Requires Session';
      _notify();
      return null;
    }
    return s;
  }

  void _logState(int sessionId, VideoPlaybackState state) =>
      _appendEntry(decodeStateChangedLogEntry(_nextEventId++, sessionId: sessionId, state: state));

  void _appendEntry(VideoEventLogEntry entry) {
    _eventLog.insert(0, entry);
    if (_eventLog.length > _maxEventEntries) {
      _eventLog.removeRange(_maxEventEntries, _eventLog.length);
    }
  }

  bool _isLive(int sessionId, int sourceGen) {
    final s = _session;
    return s != null &&
        s.sessionId == sessionId &&
        s.sourceGeneration == sourceGen &&
        s.state != VideoPlaybackState.failed;
  }

  @override
  void onBackendPrepared(int sessionId, int sourceGen, int durationMs, int width, int height) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    final nextState = s.applyPrepared(durationMs, width, height);
    if (nextState == VideoPlaybackState.playing) {
      _activeBackend.start(sessionId);
      _activeBackend.setPlaybackRate(sessionId, s.playbackRate);
    }
    _appendEntry(decodeReadyLogEntry(_nextEventId++, sessionId: sessionId, durationMs: s.durationMs, width: s.videoWidth, height: s.videoHeight));
    _logState(sessionId, nextState);
    _notify();
  }

  @override
  void onBackendCompletion(int sessionId, int sourceGen) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    if (s.looping) {
      s.atEnd = false;
      s.positionMs = 0;
      s.state = VideoPlaybackState.playing;
      _activeBackend.seekTo(sessionId, 0);
      _activeBackend.start(sessionId);
      _activeBackend.setPlaybackRate(sessionId, s.playbackRate);
      _appendEntry(decodeEndedLogEntry(_nextEventId++, sessionId: sessionId));
    } else {
      s.atEnd = true;
      s.state = VideoPlaybackState.ended;
      if (s.durationMs > 0) s.positionMs = s.durationMs;
      _appendEntry(decodeEndedLogEntry(_nextEventId++, sessionId: sessionId));
      _logState(sessionId, VideoPlaybackState.ended);
    }
    _notify();
  }

  @override
  void onBackendBufferingStart(int sessionId, int sourceGen) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    if (s.state != VideoPlaybackState.playing) return;
    s.state = VideoPlaybackState.buffering;
    _logState(sessionId, VideoPlaybackState.buffering);
    _notify();
  }

  @override
  void onBackendBufferingEnd(int sessionId, int sourceGen) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    if (s.state != VideoPlaybackState.buffering) return;
    s.state = VideoPlaybackState.playing;
    _logState(sessionId, VideoPlaybackState.playing);
    _notify();
  }

  @override
  void onBackendBufferingUpdate(int sessionId, int sourceGen, int percent) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    final pct = percent.clamp(0, 100);
    if (s.durationMs > 0) {
      s.bufferedMs = (s.durationMs * pct) ~/ 100;
      _notify();
    }
  }

  @override
  void onBackendSeekComplete(int sessionId, int sourceGen) {}

  @override
  void onBackendVideoSizeChanged(int sessionId, int sourceGen, int width, int height) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    s.videoWidth = width < 0 ? 0 : width;
    s.videoHeight = height < 0 ? 0 : height;
    _notify();
  }

  @override
  void onBackendError(int sessionId, int sourceGen, int code, String message) {
    if (!_isLive(sessionId, sourceGen)) return;
    final s = _session!;
    s.applyFailed();
    _appendEntry(decodeErrorLogEntry(_nextEventId++, sessionId: sessionId, code: code, message: message.isNotEmpty ? message : 'Video playback failed'));
    _logState(sessionId, VideoPlaybackState.failed);
    _notify();
  }

  @override
  void dispose() {
    _disposed = true;
    final active = _session;
    _session = null;
    if (active != null) {
      _activeBackend.releasePlayer(active.sessionId);
    }
    _detachActiveBackend();
    _memoryBackend.dispose();
    _channelBackend.dispose();
    super.dispose();
  }
}
