/// Web-safe (zero `dart:ffi`) platform backend seam, timer abstraction, and resize-mode helpers
/// for Video playback.
library;

import 'dart:async';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_video_tables.generated.dart';
import 'video_hybrid_types.generated.dart';

/// Normalizes a raw `NvVideoResizeMode` integer into a valid enum constant (defaulting to `contain`).
int normalizeVideoResizeMode(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.contain ||
      NvVideoResizeMode.cover ||
      NvVideoResizeMode.fill ||
      NvVideoResizeMode.none ||
      NvVideoResizeMode.scaleDown =>
        fitMode,
      _ => NvVideoResizeMode.contain,
    };

/// Callback notified when a session's decoded video dimensions change.
typedef NvVideoSizeObserver = void Function(int width, int height);

/// Cancellable periodic timer handle used by [NvVideoHost] for `progress` events.
abstract interface class NvVideoTimerHandle {
  void cancel();
}

/// Injectable periodic timer factory (defaults to [Timer.periodic]; tests may inject a manual clock).
typedef NvVideoTimerFactory = NvVideoTimerHandle Function(
  Duration interval,
  void Function() onTick,
);

final class _DartTimerHandle implements NvVideoTimerHandle {
  _DartTimerHandle(this._timer);

  final Timer _timer;

  @override
  void cancel() => _timer.cancel();
}

/// Default [NvVideoTimerFactory] backed by `dart:async` [Timer.periodic].
NvVideoTimerHandle defaultVideoTimerFactory(Duration interval, void Function() onTick) =>
    _DartTimerHandle(Timer.periodic(interval, (_) => onTick()));

/// Callbacks delivered by an [NvVideoPlatformBackend] into a video controller or host.
abstract interface class NvVideoPlatformCallbacks {
  void onBackendPrepared(int sessionId, int sourceGen, int durationMs, int width, int height);
  void onBackendCompletion(int sessionId, int sourceGen);
  void onBackendBufferingStart(int sessionId, int sourceGen);
  void onBackendBufferingEnd(int sessionId, int sourceGen);
  void onBackendBufferingUpdate(int sessionId, int sourceGen, int percent);
  void onBackendSeekComplete(int sessionId, int sourceGen);
  void onBackendVideoSizeChanged(int sessionId, int sourceGen, int width, int height);
  void onBackendError(int sessionId, int sourceGen, int code, String message);
  void onBackendPipChanged(int sessionId, bool active, bool rejected, int requestGen);
}

/// Injectable platform video player backend (OS `MethodChannel` bridge or headless in-memory test double).
abstract interface class NvVideoPlatformBackend {
  void attachCallbacks(NvVideoPlatformCallbacks? callbacks);
  VideoCapabilities capabilities();
  void createPlayer(int sessionId);
  void loadSource(int sessionId, int sourceGen, String uri);
  void resetPlayer(int sessionId);
  void start(int sessionId);
  void pause(int sessionId);
  void seekTo(int sessionId, int positionMs);
  void setVolume(int sessionId, double effectiveVolume);
  bool setPlaybackRate(int sessionId, double rate);
  void setResizeMode(int sessionId, int resizeMode);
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
  });
  int currentPositionMs(int sessionId);
  int durationMs(int sessionId);
  void attachView(int sessionId, Object viewToken, {required int resizeMode});
  void detachView(int sessionId, Object viewToken);
  void releasePlayer(int sessionId);
  void dispose();
}

/// Honest default backend when no OS video player implementation is bound.
final class UnsupportedVideoBackend implements NvVideoPlatformBackend {
  const UnsupportedVideoBackend();

  static Never _unsupported(String op) => throw DirectException(
        ModStatus.unsupported.code,
        'no OS video backend bound ($op)',
      );

  @override
  void attachCallbacks(NvVideoPlatformCallbacks? callbacks) {}

  @override
  VideoCapabilities capabilities() => const VideoCapabilities(
        supported: false,
        supportsHardwareDecode: false,
        supportsExternalTexture: false,
        supportsRateControl: false,
        supportsPip: false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  void createPlayer(int sessionId) => _unsupported('createPlayer');

  @override
  void loadSource(int sessionId, int sourceGen, String uri) => _unsupported('loadSource');

  @override
  void resetPlayer(int sessionId) {}

  @override
  void start(int sessionId) => _unsupported('start');

  @override
  void pause(int sessionId) => _unsupported('pause');

  @override
  void seekTo(int sessionId, int positionMs) => _unsupported('seekTo');

  @override
  void setVolume(int sessionId, double effectiveVolume) {}

  @override
  bool setPlaybackRate(int sessionId, double rate) => false;

  @override
  void setResizeMode(int sessionId, int resizeMode) {}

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
  }) {}

  @override
  int currentPositionMs(int sessionId) => 0;

  @override
  int durationMs(int sessionId) => 0;

  @override
  void attachView(int sessionId, Object viewToken, {required int resizeMode}) {}

  @override
  void detachView(int sessionId, Object viewToken) {}

  @override
  void releasePlayer(int sessionId) {}

  @override
  void dispose() {}
}
