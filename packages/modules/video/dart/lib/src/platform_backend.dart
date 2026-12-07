/// Platform backend seam, event sink, timer abstraction, and surface-ownership helpers for [NvVideoHost].
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'video_hybrid.generated.dart';

/// Canonicalizes a raw `NvSurfaceToken` slot id (`low 24 bits == 0` => null surface `(0, 0)`),
/// matching Rust `SurfaceId::is_null()` and Android/Apple host cores.
({int surfaceId, int reloadGen}) nvCanonicalVideoSurface(NvSurfaceToken token) {
  if ((token.surfaceId & 0x00FFFFFF) == 0) {
    return (surfaceId: 0, reloadGen: 0);
  }
  return (surfaceId: token.surfaceId, reloadGen: token.reloadGen);
}

/// Returns `true` when [caller] is authorized to access a session owned by `(ownerSurfaceId, ownerReloadGen)`.
bool nvVideoSurfaceMatches(int ownerSurfaceId, int ownerReloadGen, NvSurfaceToken caller) {
  final c = nvCanonicalVideoSurface(caller);
  if (ownerSurfaceId == 0 || c.surfaceId == 0) return true;
  return ownerSurfaceId == c.surfaceId && ownerReloadGen == c.reloadGen;
}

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

/// Sink receiving host-originated video lifecycle, progress, and error push events.
abstract interface class NvVideoEventSink {
  void onReady(NvSurfaceToken surface, int sessionId, int durationMs, int width, int height);
  void onStateChanged(NvSurfaceToken surface, int sessionId, VideoPlaybackState state);
  void onProgress(
    NvSurfaceToken surface,
    int sessionId,
    int positionMs,
    int durationMs,
    int bufferedMs,
  );
  void onEnded(NvSurfaceToken surface, int sessionId);
  void onError(NvSurfaceToken surface, int sessionId, int code, String message);
}

/// Callbacks delivered by an [NvVideoPlatformBackend] into [NvVideoHost].
abstract interface class NvVideoPlatformCallbacks {
  void onBackendPrepared(int sessionId, int sourceGen, int durationMs, int width, int height);
  void onBackendCompletion(int sessionId, int sourceGen);
  void onBackendBufferingStart(int sessionId, int sourceGen);
  void onBackendBufferingEnd(int sessionId, int sourceGen);
  void onBackendBufferingUpdate(int sessionId, int sourceGen, int percent);
  void onBackendSeekComplete(int sessionId, int sourceGen);
  void onBackendVideoSizeChanged(int sessionId, int sourceGen, int width, int height);
  void onBackendError(int sessionId, int sourceGen, int code, String message);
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
