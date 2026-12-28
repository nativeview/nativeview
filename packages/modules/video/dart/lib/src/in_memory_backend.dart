/// Deterministic in-memory [NvVideoPlatformBackend] for headless Dart/Flutter tests and SSR.
library;

import 'nv_video_tables.generated.dart';
import 'platform_backend.dart';
import 'video_hybrid_types.generated.dart';

/// Per-session inspection record inside [InMemoryVideoBackend].
final class InMemoryVideoPlayer {
  InMemoryVideoPlayer(this.sessionId);

  final int sessionId;
  int currentSourceGen = 0;
  String? loadedUri;
  bool playing = false;
  bool released = false;
  int positionMs = 0;
  int durationMs = 0;
  double effectiveVolume = 1.0;
  double appliedRate = 1.0;
  int resizeMode = NvVideoResizeMode.contain;
  bool controls = true;
  String posterUri = '';
  int sampling = 0;
  double positionX = 0.5;
  double positionY = 0.5;
  double viewX = 0.0;
  double viewY = 0.0;
  double viewW = 1.0;
  double viewH = 1.0;
  bool pip = false;
  int presentationUpdateCount = 0;
  final List<double> appliedRates = <double>[];
  final List<int> seekHistoryMs = <int>[];
  final List<Object> attachedViews = <Object>[];
  int startCount = 0;
  int pauseCount = 0;
  int resetCount = 0;
}

/// Deterministic headless [NvVideoPlatformBackend] exercising the full [NvVideoHost] state machine.
base class InMemoryVideoBackend implements NvVideoPlatformBackend {
  InMemoryVideoBackend({
    this.supportsRateControl = true,
    this.autoCompleteSeek = true,
    this.failLoadWith,
    VideoCapabilities? customCapabilities,
  }) : _capabilities = customCapabilities ??
            VideoCapabilities(
              supported: true,
              supportsHardwareDecode: true,
              supportsExternalTexture: true,
              supportsRateControl: supportsRateControl,
              supportsPip: false,
              reserved0: 0,
              reserved1: 0,
              reserved2: 0,
            );

  bool supportsRateControl;
  bool autoCompleteSeek;
  String? failLoadWith;

  final VideoCapabilities _capabilities;
  final Map<int, InMemoryVideoPlayer> _players = <int, InMemoryVideoPlayer>{};
  NvVideoPlatformCallbacks? _callbacks;

  InMemoryVideoPlayer? playerOf(int sessionId) => _players[sessionId];
  int get playerCount => _players.length;

  @override
  void attachCallbacks(NvVideoPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
  }

  @override
  VideoCapabilities capabilities() => _capabilities;

  @override
  void createPlayer(int sessionId) {
    _players[sessionId] = InMemoryVideoPlayer(sessionId);
  }

  @override
  void loadSource(int sessionId, int sourceGen, String uri) {
    final p = _players[sessionId];
    if (p == null) return;
    p.currentSourceGen = sourceGen;
    if (failLoadWith != null) {
      throw StateError(failLoadWith!);
    }
    p.loadedUri = uri;
    p.playing = false;
    p.positionMs = 0;
  }

  @override
  void resetPlayer(int sessionId) {
    final p = _players[sessionId];
    if (p == null) return;
    p.resetCount++;
    p.playing = false;
    p.loadedUri = null;
    p.positionMs = 0;
    p.durationMs = 0;
    p.appliedRate = 1.0;
  }

  @override
  void start(int sessionId) {
    final p = _players[sessionId];
    if (p == null) return;
    p.playing = true;
    p.startCount++;
  }

  @override
  void pause(int sessionId) {
    final p = _players[sessionId];
    if (p == null) return;
    p.playing = false;
    p.pauseCount++;
  }

  @override
  void seekTo(int sessionId, int positionMs) {
    final p = _players[sessionId];
    if (p == null) return;
    p.positionMs = positionMs;
    p.seekHistoryMs.add(positionMs);
    if (autoCompleteSeek) {
      _callbacks?.onBackendSeekComplete(sessionId, p.currentSourceGen);
    }
  }

  @override
  void setVolume(int sessionId, double effectiveVolume) {
    _players[sessionId]?.effectiveVolume = effectiveVolume;
  }

  @override
  bool setPlaybackRate(int sessionId, double rate) {
    if (!supportsRateControl) return false;
    final p = _players[sessionId];
    if (p == null) return false;
    p.appliedRate = rate;
    p.appliedRates.add(rate);
    return true;
  }

  @override
  void setResizeMode(int sessionId, int resizeMode) {
    _players[sessionId]?.resizeMode = resizeMode;
  }

  @override
  void setViewPresentation(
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
    final p = _players[sessionId];
    if (p == null) return;
    p.controls = controls;
    p.posterUri = posterUri;
    p.sampling = sampling;
    p.positionX = positionX;
    p.positionY = positionY;
    p.viewX = viewX;
    p.viewY = viewY;
    p.viewW = viewW;
    p.viewH = viewH;
    p.pip = pip;
    p.presentationUpdateCount++;
  }

  @override
  int currentPositionMs(int sessionId) => _players[sessionId]?.positionMs ?? 0;

  @override
  int durationMs(int sessionId) => _players[sessionId]?.durationMs ?? 0;

  @override
  void attachView(int sessionId, Object viewToken, {required int resizeMode}) {
    final p = _players[sessionId];
    if (p == null) return;
    p.resizeMode = resizeMode;
    if (!p.attachedViews.any((v) => identical(v, viewToken))) {
      p.attachedViews.add(viewToken);
    }
  }

  @override
  void detachView(int sessionId, Object viewToken) {
    _players[sessionId]?.attachedViews.removeWhere((v) => identical(v, viewToken));
  }

  @override
  void releasePlayer(int sessionId) {
    final p = _players.remove(sessionId);
    if (p != null) {
      p.released = true;
      p.playing = false;
      p.attachedViews.clear();
    }
  }

  @override
  void dispose() {
    for (final p in _players.values) {
      p.released = true;
      p.playing = false;
      p.attachedViews.clear();
    }
    _players.clear();
  }

  void setCurrentPositionMs(int sessionId, int positionMs) {
    final p = _players[sessionId];
    if (p != null) p.positionMs = positionMs;
  }

  void simulatePrepared(
    int sessionId, {
    required int durationMs,
    required int width,
    required int height,
    int? sourceGen,
  }) {
    final p = _players[sessionId];
    if (p != null) p.durationMs = durationMs;
    _callbacks?.onBackendPrepared(
      sessionId,
      sourceGen ?? p?.currentSourceGen ?? 0,
      durationMs,
      width,
      height,
    );
  }

  void simulateBufferingStart(int sessionId, {int? sourceGen}) {
    final p = _players[sessionId];
    _callbacks?.onBackendBufferingStart(sessionId, sourceGen ?? p?.currentSourceGen ?? 0);
  }

  void simulateBufferingEnd(int sessionId, {int? sourceGen}) {
    final p = _players[sessionId];
    _callbacks?.onBackendBufferingEnd(sessionId, sourceGen ?? p?.currentSourceGen ?? 0);
  }

  void simulateBufferingUpdate(int sessionId, int percent, {int? sourceGen}) {
    final p = _players[sessionId];
    _callbacks?.onBackendBufferingUpdate(sessionId, sourceGen ?? p?.currentSourceGen ?? 0, percent);
  }

  void simulateSeekComplete(int sessionId, {int? sourceGen}) {
    final p = _players[sessionId];
    _callbacks?.onBackendSeekComplete(sessionId, sourceGen ?? p?.currentSourceGen ?? 0);
  }

  void simulateVideoSizeChanged(int sessionId, int width, int height, {int? sourceGen}) {
    final p = _players[sessionId];
    _callbacks?.onBackendVideoSizeChanged(
      sessionId,
      sourceGen ?? p?.currentSourceGen ?? 0,
      width,
      height,
    );
  }

  void simulateCompletion(int sessionId, {int? sourceGen}) {
    final p = _players[sessionId];
    if (p != null) p.playing = false;
    _callbacks?.onBackendCompletion(sessionId, sourceGen ?? p?.currentSourceGen ?? 0);
  }

  void simulateError(int sessionId, int code, String message, {int? sourceGen}) {
    final p = _players[sessionId];
    if (p != null) p.playing = false;
    _callbacks?.onBackendError(sessionId, sourceGen ?? p?.currentSourceGen ?? 0, code, message);
  }
}
