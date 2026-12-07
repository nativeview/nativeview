/// Platform backend seam, event sink, and surface-ownership helpers for [NvWebViewHost].
library;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'webview_hybrid.generated.dart';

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

/// Callbacks delivered by a [NvWebViewPlatformBackend] into [NvWebViewHost].
abstract interface class NvWebViewPlatformCallbacks {
  bool shouldAllowNavigation(int sessionId, String url);
  void onNavigationStarted(int sessionId, String url);
  void onProgressChanged(int sessionId, int progressBps);
  void onNavigationFinished(
    int sessionId,
    String url, {
    required bool canGoBack,
    required bool canGoForward,
  });
  void onNavigationError(int sessionId, int code, String message, {bool isMainFrame = true});
  void onScriptMessage(int sessionId, String body);
}

/// Injectable platform WebView adapter (OS `MethodChannel` bridge or headless in-memory test double).
abstract interface class NvWebViewPlatformBackend {
  void attachCallbacks(NvWebViewPlatformCallbacks? callbacks);
  WebViewCapabilities capabilities();
  void createSession(int sessionId, WebViewConfig config, String? validatedInitialUrl);
  void destroySession(int sessionId);
  void navigate(int sessionId, String validatedUrl);
  void loadHtml(int sessionId, String html, String? validatedBaseUrl);
  void reload(int sessionId);
  void stopLoading(int sessionId);
  void goBack(int sessionId);
  void goForward(int sessionId);
  void setAllowsBackForward(int sessionId, bool enabled);
  void setScrollable(int sessionId, bool scrollable);
  void postMessage(int sessionId, String message);
  Future<String> evaluateScript(int sessionId, String script, {int requestId = 0});
  void cancelEvaluateScript(int requestId);
  bool canGoBack(int sessionId);
  bool canGoForward(int sessionId);
  String? liveUrl(int sessionId);
  void attachView(int sessionId, Object viewToken, {required bool scrollable});
  void detachView(int sessionId, Object viewToken);
  void dispose();
}

/// Honest default backend when no OS WebView implementation is bound.
final class UnsupportedWebViewBackend implements NvWebViewPlatformBackend {
  const UnsupportedWebViewBackend();

  static Never _unsupported(String op) => throw DirectException(
        ModStatus.unsupported.code,
        'no OS WebView backend bound ($op)',
      );

  @override
  void attachCallbacks(NvWebViewPlatformCallbacks? callbacks) {}

  @override
  WebViewCapabilities capabilities() => const WebViewCapabilities(
        supported: false,
        supportsEvaluateScript: false,
        supportsPostMessage: false,
        supportsHistoryQuery: false,
        supportsLoadHtml: false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  void createSession(int sessionId, WebViewConfig config, String? validatedInitialUrl) =>
      _unsupported('createSession');

  @override
  void destroySession(int sessionId) {}

  @override
  void navigate(int sessionId, String validatedUrl) => _unsupported('navigate');

  @override
  void loadHtml(int sessionId, String html, String? validatedBaseUrl) => _unsupported('loadHtml');

  @override
  void reload(int sessionId) => _unsupported('reload');

  @override
  void stopLoading(int sessionId) => _unsupported('stopLoading');

  @override
  void goBack(int sessionId) => _unsupported('goBack');

  @override
  void goForward(int sessionId) => _unsupported('goForward');

  @override
  void setAllowsBackForward(int sessionId, bool enabled) => _unsupported('setAllowsBackForward');

  @override
  void setScrollable(int sessionId, bool scrollable) {}

  @override
  void postMessage(int sessionId, String message) => _unsupported('postMessage');

  @override
  Future<String> evaluateScript(int sessionId, String script, {int requestId = 0}) =>
      Future<String>.error(DirectException(ModStatus.unsupported.code, 'no OS WebView backend bound (evaluateScript)'));

  @override
  void cancelEvaluateScript(int requestId) {}

  @override
  bool canGoBack(int sessionId) => false;

  @override
  bool canGoForward(int sessionId) => false;

  @override
  String? liveUrl(int sessionId) => null;

  @override
  void attachView(int sessionId, Object viewToken, {required bool scrollable}) {}

  @override
  void detachView(int sessionId, Object viewToken) {}

  @override
  void dispose() {}
}
