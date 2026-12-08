/// Native-only `dart:ffi` (`NvSurfaceToken`) surface-ownership helpers and event sink for
/// [NvWebViewHost].
library;

import 'package:nativeview_host/ffi.dart';

/// Canonicalizes a raw `NvSurfaceToken` slot id (`low 24 bits == 0` => null surface `(0, 0)`),
/// matching Rust `SurfaceId::is_null()` and Android/Apple host cores.
({int surfaceId, int reloadGen}) nvCanonicalWebViewSurface(NvSurfaceToken token) {
  if ((token.surfaceId & 0x00FFFFFF) == 0) {
    return (surfaceId: 0, reloadGen: 0);
  }
  return (surfaceId: token.surfaceId, reloadGen: token.reloadGen);
}

/// Returns `true` when [caller] is authorized to access a session owned by `(ownerSurfaceId, ownerReloadGen)`.
bool nvWebViewSurfaceMatches(int ownerSurfaceId, int ownerReloadGen, NvSurfaceToken caller) {
  final c = nvCanonicalWebViewSurface(caller);
  if (ownerSurfaceId == 0 || c.surfaceId == 0) return true;
  return ownerSurfaceId == c.surfaceId && ownerReloadGen == c.reloadGen;
}

/// Sink receiving host-originated WebView lifecycle and script-message push events.
abstract interface class NvWebViewEventSink {
  void onLoadStart(NvSurfaceToken surface, int sessionId, String url);
  void onLoadEnd(NvSurfaceToken surface, int sessionId, String url, bool canGoBack, bool canGoForward);
  void onError(NvSurfaceToken surface, int sessionId, int code, String message);
  void onMessage(NvSurfaceToken surface, int sessionId, String body);
}
