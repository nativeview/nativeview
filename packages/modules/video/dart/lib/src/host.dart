/// Surface-scoped Direct-FFI Video control plane ([VideoProvider], `interface_id = 0x001C`)
/// enforcing single-source [NvVideoUriPolicy], anti-oracle `NOT_FOUND` ownership, multi-view
/// attachment + `allowBackgroundAudio` auto-pause, and Direct-FFI push events.
library;

import 'dart:collection';
import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'platform_backend.dart';
import 'session.dart';
import 'surface.dart';
import 'uri_policy.dart';
import 'video_hybrid.generated.dart';

/// Surface-scoped Direct-FFI video playback control-plane host matching Apple & Android leaves.
final class NvVideoHost extends VideoProvider
    implements NvVideoPlatformCallbacks, VideoSessionEventEmitter {
  NvVideoHost({
    NvVideoPlatformBackend? backend,
    NvVideoEventSink? eventSink,
    this.schemePolicy = NvMediaUriSchemePolicy.native,
    NvVideoTimerFactory? timerFactory,
  })  : _backend = backend ?? const UnsupportedVideoBackend(),
        _eventSink = eventSink,
        _timerFactory = timerFactory ?? defaultVideoTimerFactory {
    _backend.attachCallbacks(this);
  }

  final NvMediaUriSchemePolicy schemePolicy;
  final NvVideoTimerFactory _timerFactory;

  NvVideoPlatformBackend _backend;
  NvVideoEventSink? _eventSink;
  NvDirectEventSink? _directEventSink;
  final LinkedHashMap<int, NvManagedVideoSession> _sessions =
      LinkedHashMap<int, NvManagedVideoSession>();
  final NvSessionIdAllocator _sessionIds = NvSessionIdAllocator();
  bool _disposed = false;

  NvVideoPlatformBackend get backend => _backend;

  set backend(NvVideoPlatformBackend value) {
    if (identical(value, _backend)) return;
    if (_disposed) {
      throw StateError('Cannot replace backend on a disposed NvVideoHost');
    }
    if (_sessions.isNotEmpty) {
      throw StateError('Cannot replace backend while ${_sessions.length} video session(s) are active');
    }
    _backend.attachCallbacks(null);
    _backend = value;
    _backend.attachCallbacks(this);
  }

  void setEventSink(NvVideoEventSink? sink) {
    _eventSink = sink;
  }

  void attachDirectEventSink(NvDirectEventSink sink) {
    _directEventSink = sink;
  }

  void detachDirectEventSink() {
    _directEventSink = null;
  }

  int get sessionCount => _sessions.length;
  bool get isDisposed => _disposed;

  bool hasActiveProgressTimer(int sessionId) =>
      _sessions[sessionId]?.hasActiveProgressTimer ?? false;

  ({int width, int height})? videoDimensionsOf(int sessionId) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return null;
    return (width: s.videoWidth, height: s.videoHeight);
  }

  int attachedViewCount(int sessionId) => _sessions[sessionId]?.attachments.length ?? 0;

  /// Returns `true` when [sessionId] is live and [viewToken] is currently attached to it.
  bool isViewAttached(int sessionId, Object viewToken) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return false;
    return s.attachments.any((a) => identical(a.key, viewToken));
  }

  /// Validates [rawPosterUri] against [schemePolicy], returning `''` when empty or blocked.
  String sanitizePosterUri(String rawPosterUri) {
    if (rawPosterUri.isEmpty) return '';
    try {
      return NvVideoUriPolicy.validateMediaUri(rawPosterUri, policy: schemePolicy);
    } on DirectException {
      return '';
    }
  }

  NvManagedVideoSession _requireSession(NvSurfaceToken surface, int sessionId) {
    final s = _sessions[sessionId];
    if (s == null || s.released || !s.matchesSurface(surface)) {
      throw DirectException(ModStatus.notFound.code, 'video session $sessionId not found');
    }
    return s;
  }

  @override
  VideoCapabilities capabilities(NvSurfaceToken surface) => _backend.capabilities();

  @override
  int createSession(NvSurfaceToken surface, VideoPlayerConfig config) {
    if (_disposed) {
      throw DirectException(ModStatus.nullHandle.code, 'video host is disposed');
    }
    final validatedUri = config.sourceUri.isEmpty
        ? ''
        : NvVideoUriPolicy.validateMediaUri(config.sourceUri, policy: schemePolicy);
    final volume = NvVideoUriPolicy.validateVolume(config.volume);
    final rate = NvVideoUriPolicy.validatePlaybackRate(
      config.playbackRate == 0.0 ? 1.0 : config.playbackRate,
    );
    final canonical = nvCanonicalVideoSurface(surface);
    final initialState =
        validatedUri.isEmpty ? VideoPlaybackState.idle : VideoPlaybackState.loading;
    final sid = _sessionIds.allocate(_sessions.containsKey);
    final session = NvManagedVideoSession(
      sessionId: sid,
      ownerSurfaceId: canonical.surfaceId,
      ownerReloadGen: canonical.reloadGen,
      backend: _backend,
      emitter: this,
      timerFactory: _timerFactory,
      sourceUri: validatedUri,
      autoplay: config.autoplay,
      volume: volume,
      muted: config.muted,
      looping: config.looping,
      playbackRate: rate,
      allowBackgroundAudio: config.allowBackgroundAudio,
      progressIntervalMs: config.progressIntervalMs < 0 ? 0 : config.progressIntervalMs,
      state: initialState,
    );

    _sessions[sid] = session;
    try {
      _backend.createPlayer(sid);
    } on Object {
      _sessions.remove(sid);
      session.released = true;
      rethrow;
    }
    session.pendingPlay = validatedUri.isNotEmpty && config.autoplay;
    session.applyAudio();

    if (validatedUri.isNotEmpty) {
      final gen = session.sourceGeneration;
      emitStateChanged(session, VideoPlaybackState.loading);
      if (session.isLiveSource(gen)) {
        final loadFailure = session.loadValidatedSource(validatedUri, gen);
        if (loadFailure != null) {
          emitError(session, ModStatus.ioError.code, loadFailure);
          emitStateChanged(session, VideoPlaybackState.failed);
        }
      }
    }
    return sid;
  }

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    _sessions.remove(sessionId);
    s.release();
  }

  @override
  void setSource(NvSurfaceToken surface, int sessionId, String uri) {
    // Authorize ownership BEFORE validating URI to prevent cross-surface existence oracles.
    final s = _requireSession(surface, sessionId);
    final validatedUri = NvVideoUriPolicy.validateMediaUri(uri, policy: schemePolicy);
    s.cancelProgressTimer();
    s.sourceGeneration++;
    final gen = s.sourceGeneration;
    s.sourceUri = validatedUri;
    s.prepared = false;
    s.atEnd = false;
    s.pendingPlay = s.autoplay;
    final hadDims = s.videoWidth != 0 || s.videoHeight != 0;
    s.pendingSeekOnPrepareMs = null;
    s.clearPendingSeek();
    s.appliedPlaybackRate = 1.0;
    s.positionMs = 0;
    s.durationMs = 0;
    s.bufferedMs = 0;
    s.videoWidth = 0;
    s.videoHeight = 0;
    s.state = VideoPlaybackState.loading;

    if (hadDims) {
      s.notifyVideoSize(0, 0);
    }
    _backend.resetPlayer(sessionId);
    s.applyAudio();
    emitStateChanged(s, VideoPlaybackState.loading);
    if (!s.isLiveSource(gen)) return;
    final loadFailure = s.loadValidatedSource(validatedUri, gen);
    if (loadFailure != null) {
      emitError(s, ModStatus.ioError.code, loadFailure);
      emitStateChanged(s, VideoPlaybackState.failed);
    }
  }

  @override
  void play(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    if (s.state == VideoPlaybackState.failed) {
      throw DirectException(ModStatus.invalidArg.code, 'session $sessionId is in FAILED state');
    }
    if (!s.prepared) {
      s.pendingPlay = true;
      return;
    }
    if (s.state == VideoPlaybackState.ended && s.atEnd) {
      s.beginSeek(0);
    }
    s.atEnd = false;
    s.pendingPlay = false;
    final changed = s.state != VideoPlaybackState.playing;
    s.state = VideoPlaybackState.playing;
    _backend.start(sessionId);
    s.applyRateIfNeeded();
    s.syncProgressTimer();
    if (changed) {
      emitStateChanged(s, VideoPlaybackState.playing);
    }
  }

  @override
  void pause(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    if (s.state == VideoPlaybackState.failed) return;
    if (s.pausePlayback()) {
      emitStateChanged(s, VideoPlaybackState.paused);
    }
  }

  @override
  void seekMs(NvSurfaceToken surface, int sessionId, int positionMs) {
    final s = _requireSession(surface, sessionId);
    final target = clampVideoSeekMs(positionMs, s.durationMs);
    s.positionMs = target;
    s.atEnd = false;
    if (s.prepared) {
      s.pendingSeekOnPrepareMs = null;
      s.beginSeek(target);
    } else {
      s.pendingSeekOnPrepareMs = target;
      s.clearPendingSeek();
    }
  }

  @override
  void setVolume(NvSurfaceToken surface, int sessionId, double volume) {
    final s = _requireSession(surface, sessionId);
    final validated = NvVideoUriPolicy.validateVolume(volume);
    s.volume = validated;
    s.applyAudio();
  }

  @override
  void setMuted(NvSurfaceToken surface, int sessionId, bool muted) {
    final s = _requireSession(surface, sessionId);
    s.muted = muted;
    s.applyAudio();
  }

  @override
  void setLooping(NvSurfaceToken surface, int sessionId, bool looping) {
    final s = _requireSession(surface, sessionId);
    s.looping = looping;
  }

  @override
  void setPlaybackRate(NvSurfaceToken surface, int sessionId, double rate) {
    final s = _requireSession(surface, sessionId);
    final validated = NvVideoUriPolicy.validatePlaybackRate(rate);
    s.playbackRate = validated;
    if (s.prepared && s.state == VideoPlaybackState.playing) {
      s.applyRateIfNeeded();
    }
  }

  @override
  void setAllowBackgroundAudio(NvSurfaceToken surface, int sessionId, bool allow) {
    final s = _requireSession(surface, sessionId);
    s.allowBackgroundAudio = allow;
  }

  @override
  void setProgressIntervalMs(NvSurfaceToken surface, int sessionId, int intervalMs) {
    final s = _requireSession(surface, sessionId);
    final normalized = intervalMs < 0 ? 0 : intervalMs;
    if (s.progressIntervalMs == normalized) return;
    s.progressIntervalMs = normalized;
    s.syncProgressTimer();
  }

  @override
  VideoPlaybackSnapshot playbackState(NvSurfaceToken surface, int sessionId) =>
      _requireSession(surface, sessionId).snapshot();

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {
    final canonical = nvCanonicalVideoSurface(surface);
    if (canonical.surfaceId == 0) return;
    final doomed = _sessions.values
        .where((s) =>
            s.ownerSurfaceId == canonical.surfaceId && s.ownerReloadGen == canonical.reloadGen)
        .toList(growable: false);
    for (final s in doomed) {
      _sessions.remove(s.sessionId);
      s.release();
    }
  }

  /// Attaches a presentation view [viewToken] to [sessionId] with optional [sizeObserver] and [resizeMode].
  bool attachSessionView(
    int sessionId,
    Object viewToken, {
    NvVideoSizeObserver? sizeObserver,
    int? resizeMode,
  }) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return false;
    final idx = s.attachments.indexWhere((a) => identical(a.key, viewToken));
    if (idx >= 0) {
      s.attachments[idx] = VideoViewAttachment(viewToken, sizeObserver);
    } else {
      s.attachments.add(VideoViewAttachment(viewToken, sizeObserver));
    }
    if (resizeMode != null) {
      s.resizeMode = normalizeVideoResizeMode(resizeMode);
      s.applyResizeMode();
    }
    _backend.attachView(sessionId, viewToken, resizeMode: s.resizeMode);
    if (s.videoWidth > 0 && s.videoHeight > 0) {
      sizeObserver?.call(s.videoWidth, s.videoHeight);
    }
    return true;
  }

  /// Updates the active resize mode (`contain` / `cover` / `fill`) for [sessionId].
  void updateSessionResizeMode(int sessionId, int resizeMode) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return;
    final norm = normalizeVideoResizeMode(resizeMode);
    if (s.resizeMode != norm) {
      s.resizeMode = norm;
      s.applyResizeMode();
    }
  }

  /// Forwards live presentation props (`controls`, validated `posterUri`, `sampling`, framing, `pip`).
  void updateSessionPresentation(
    int sessionId, {
    required bool controls,
    required String posterUri,
    required int sampling,
    double positionX = 0.5,
    double positionY = 0.5,
    double viewX = 0.0,
    double viewY = 0.0,
    double viewW = 1.0,
    double viewH = 1.0,
    bool pip = false,
    int pipRequestGen = 0,
  }) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return;
    _backend.setViewPresentation(
      sessionId,
      controls: controls,
      posterUri: sanitizePosterUri(posterUri),
      sampling: sampling,
      positionX: positionX,
      positionY: positionY,
      viewX: viewX,
      viewY: viewY,
      viewW: viewW,
      viewH: viewH,
      pip: pip,
      pipRequestGen: pipRequestGen,
    );
  }

  /// Detaches presentation view [viewToken] from [sessionId]; auto-pauses when no views remain
  /// and `!allowBackgroundAudio`.
  void detachSessionView(int sessionId, Object viewToken) {
    final s = _sessions[sessionId];
    if (s == null || s.released) return;
    final removed = s.attachments.any((a) => identical(a.key, viewToken));
    if (!removed) return;
    s.attachments.removeWhere((a) => identical(a.key, viewToken));
    _backend.detachView(sessionId, viewToken);
    if (s.maybeAutoPauseOnNoViews()) {
      emitStateChanged(s, VideoPlaybackState.paused);
    }
  }

  void dispose() {
    if (_disposed) return;
    _disposed = true;
    final live = _sessions.values.toList(growable: false);
    _sessions.clear();
    for (final s in live) {
      s.release();
    }
    _backend.attachCallbacks(null);
    _backend.dispose();
    _eventSink = null;
    _directEventSink = null;
  }

  @override
  void onBackendPrepared(int sessionId, int sourceGen, int durationMs, int width, int height) =>
      _sessions[sessionId]?.handlePrepared(sourceGen, durationMs, width, height);

  @override
  void onBackendCompletion(int sessionId, int sourceGen) =>
      _sessions[sessionId]?.handleCompletion(sourceGen);

  @override
  void onBackendBufferingStart(int sessionId, int sourceGen) =>
      _sessions[sessionId]?.handleBufferingStart(sourceGen);

  @override
  void onBackendBufferingEnd(int sessionId, int sourceGen) =>
      _sessions[sessionId]?.handleBufferingEnd(sourceGen);

  @override
  void onBackendBufferingUpdate(int sessionId, int sourceGen, int percent) =>
      _sessions[sessionId]?.handleBufferingUpdate(sourceGen, percent);

  @override
  void onBackendSeekComplete(int sessionId, int sourceGen) =>
      _sessions[sessionId]?.handleSeekComplete(sourceGen);

  @override
  void onBackendVideoSizeChanged(int sessionId, int sourceGen, int width, int height) =>
      _sessions[sessionId]?.handleVideoSizeChanged(sourceGen, width, height);

  @override
  void onBackendError(int sessionId, int sourceGen, int code, String message) =>
      _sessions[sessionId]?.handleError(sourceGen, code, message);

  @override
  void emitReady(NvManagedVideoSession session, int durationMs, int width, int height) {
    final token = session.ownerToken;
    _eventSink?.onReady(token, session.sessionId, durationMs, width, height);
    if (_disposed || session.released) return;
    final direct = _directEventSink;
    if (session.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoReady(
        direct,
        token,
        VideoReadyEvent(
          sessionId: session.sessionId,
          durationMs: durationMs,
          width: width,
          height: height,
        ),
      );
    }
  }

  @override
  void emitStateChanged(NvManagedVideoSession session, VideoPlaybackState state) {
    final token = session.ownerToken;
    _eventSink?.onStateChanged(token, session.sessionId, state);
    if (_disposed || session.released) return;
    final direct = _directEventSink;
    if (session.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoStateChanged(
        direct,
        token,
        VideoStateChangedEvent(sessionId: session.sessionId, state: state),
      );
    }
  }

  @override
  void emitProgress(
    NvManagedVideoSession session,
    int positionMs,
    int durationMs,
    int bufferedMs,
  ) {
    final token = session.ownerToken;
    _eventSink?.onProgress(token, session.sessionId, positionMs, durationMs, bufferedMs);
    if (_disposed || session.released) return;
    final direct = _directEventSink;
    if (session.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoProgress(
        direct,
        token,
        VideoProgressEvent(
          sessionId: session.sessionId,
          positionMs: positionMs,
          durationMs: durationMs,
          bufferedMs: bufferedMs,
        ),
      );
    }
  }

  @override
  void emitEnded(NvManagedVideoSession session) {
    final token = session.ownerToken;
    _eventSink?.onEnded(token, session.sessionId);
    if (_disposed || session.released) return;
    final direct = _directEventSink;
    if (session.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoEnded(direct, token, VideoEndedEvent(sessionId: session.sessionId));
    }
  }

  @override
  void onBackendPipChanged(int sessionId, bool active, bool rejected, int requestGen) {
    notifyPipChanged(sessionId, active: active, rejected: rejected, requestGen: requestGen);
  }

  /// Emits an authoritative Picture-in-Picture transition/rejection event on the direct event sink.
  void notifyPipChanged(
    int sessionId, {
    required bool active,
    required bool rejected,
    int requestGen = 0,
  }) {
    if (_disposed) return;
    final s = _sessions[sessionId];
    if (s == null || s.released) return;
    final direct = _directEventSink;
    if (s.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoPipChanged(
        direct,
        s.ownerToken,
        VideoPipChangedEvent(
          sessionId: s.sessionId,
          active: active,
          rejected: rejected,
          requestGen: requestGen,
        ),
      );
    }
  }

  @override
  void emitError(NvManagedVideoSession session, int code, String message) {
    final token = session.ownerToken;
    _eventSink?.onError(token, session.sessionId, code, message);
    if (_disposed || session.released) return;
    final direct = _directEventSink;
    if (session.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitVideoError(
        direct,
        token,
        VideoErrorEvent(sessionId: session.sessionId, code: code, message: message),
      );
    }
  }
}
