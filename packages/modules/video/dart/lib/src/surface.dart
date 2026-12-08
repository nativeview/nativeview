/// Native-only `dart:ffi` (`NvSurfaceToken`) surface-ownership helpers and event sink for
/// [NvVideoHost].
library;

import 'package:nativeview_host/ffi.dart';

import 'video_hybrid_types.generated.dart';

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
