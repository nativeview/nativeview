/// Deterministic in-memory [NvWebViewPlatformBackend] for headless Dart/Flutter tests and SSR.
library;

import 'dart:async';

import 'platform_backend.dart';
import 'webview_hybrid_types.generated.dart';

/// Optional deterministic script evaluator hook for [InMemoryWebViewBackend].
typedef InMemoryWebViewScriptEvaluator = FutureOr<String> Function(
  int sessionId,
  String script,
  int requestId,
);

/// Read-only inspection state for one session in [InMemoryWebViewBackend].
final class InMemoryWebViewSession {
  InMemoryWebViewSession({
    required this.sessionId,
    required this.config,
  });

  final int sessionId;
  final WebViewConfig config;
  final List<String> history = <String>[];
  int historyIndex = -1;
  String? html;
  String? baseUrl;
  bool allowsBackForward = true;
  bool scrollable = true;
  Object? attachedViewToken;
  final List<String> postedMessages = <String>[];
  final List<String> evaluatedScripts = <String>[];
  int reloadCount = 0;
  int stopLoadingCount = 0;

  String get currentUrl =>
      (historyIndex >= 0 && historyIndex < history.length) ? history[historyIndex] : '';

  String? get dataPartition => config.dataPartition;
  bool get ephemeral => config.ephemeral;

  bool get canGoBack => historyIndex > 0;
  bool get canGoForward => historyIndex >= 0 && historyIndex + 1 < history.length;
}

/// Deterministic in-memory [NvWebViewPlatformBackend] with full history, messaging, and script simulation.
base class InMemoryWebViewBackend implements NvWebViewPlatformBackend {
  InMemoryWebViewBackend({
    this.autoCompleteNavigation = true,
    this.scriptEvaluator,
    WebViewCapabilities? customCapabilities,
  }) : _capabilities = customCapabilities ??
            const WebViewCapabilities(
              supported: true,
              supportsEvaluateScript: true,
              supportsPostMessage: true,
              supportsHistoryQuery: true,
              supportsLoadHtml: true,
              reserved0: 0,
              reserved1: 0,
              reserved2: 0,
            );

  /// When `true`, `createSession`/`navigate`/`loadHtml`/`goBack`/`goForward`/`reload`
  /// immediately fire `onNavigationStarted` -> `onProgressChanged(5000)` -> `onNavigationFinished`.
  bool autoCompleteNavigation;

  /// Optional custom evaluator for `evaluateScript` (may return an unresolved `Future<String>`
  /// to exercise mid-flight cancellation).
  InMemoryWebViewScriptEvaluator? scriptEvaluator;

  final WebViewCapabilities _capabilities;
  final Map<int, InMemoryWebViewSession> _sessions = <int, InMemoryWebViewSession>{};
  final List<int> cancelledRequestIds = <int>[];
  NvWebViewPlatformCallbacks? _callbacks;

  InMemoryWebViewSession? sessionOf(int sessionId) => _sessions[sessionId];
  int get sessionCount => _sessions.length;

  @override
  void attachCallbacks(NvWebViewPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
  }

  @override
  WebViewCapabilities capabilities() => _capabilities;

  @override
  void createSession(int sessionId, WebViewConfig config, String? validatedInitialUrl) {
    final s = InMemoryWebViewSession(sessionId: sessionId, config: config)
      ..allowsBackForward = config.allowsBackForward;
    _sessions[sessionId] = s;
    if (validatedInitialUrl != null) {
      _pushHistory(s, validatedInitialUrl);
      if (autoCompleteNavigation) {
        _completeCycle(s, validatedInitialUrl);
      } else {
        _callbacks?.onNavigationStarted(sessionId, validatedInitialUrl);
      }
    }
  }

  @override
  void destroySession(int sessionId) {
    _sessions.remove(sessionId);
  }

  @override
  void navigate(int sessionId, String validatedUrl) {
    final s = _sessions[sessionId];
    if (s == null) return;
    s.html = null;
    s.baseUrl = null;
    _pushHistory(s, validatedUrl);
    if (autoCompleteNavigation) {
      _completeCycle(s, validatedUrl);
    } else {
      _callbacks?.onNavigationStarted(sessionId, validatedUrl);
    }
  }

  @override
  void loadHtml(int sessionId, String html, String? validatedBaseUrl) {
    final s = _sessions[sessionId];
    if (s == null) return;
    s.html = html;
    s.baseUrl = validatedBaseUrl;
    final effective = validatedBaseUrl ?? 'about:blank';
    _pushHistory(s, effective);
    if (autoCompleteNavigation) {
      _completeCycle(s, effective);
    } else {
      _callbacks?.onNavigationStarted(sessionId, effective);
    }
  }

  @override
  void reload(int sessionId) {
    final s = _sessions[sessionId];
    if (s == null) return;
    s.reloadCount++;
    final url = s.currentUrl;
    if (url.isNotEmpty) {
      if (autoCompleteNavigation) {
        _completeCycle(s, url);
      } else {
        _callbacks?.onNavigationStarted(sessionId, url);
      }
    }
  }

  @override
  void stopLoading(int sessionId) {
    final s = _sessions[sessionId];
    if (s != null) s.stopLoadingCount++;
  }

  @override
  void goBack(int sessionId) {
    final s = _sessions[sessionId];
    if (s == null || !s.canGoBack) return;
    s.historyIndex--;
    if (autoCompleteNavigation) {
      _completeCycle(s, s.currentUrl);
    } else {
      _callbacks?.onNavigationStarted(sessionId, s.currentUrl);
    }
  }

  @override
  void goForward(int sessionId) {
    final s = _sessions[sessionId];
    if (s == null || !s.canGoForward) return;
    s.historyIndex++;
    if (autoCompleteNavigation) {
      _completeCycle(s, s.currentUrl);
    } else {
      _callbacks?.onNavigationStarted(sessionId, s.currentUrl);
    }
  }

  @override
  void setAllowsBackForward(int sessionId, bool enabled) {
    _sessions[sessionId]?.allowsBackForward = enabled;
  }

  @override
  void setScrollable(int sessionId, bool scrollable) {
    _sessions[sessionId]?.scrollable = scrollable;
  }

  @override
  void postMessage(int sessionId, String message) {
    _sessions[sessionId]?.postedMessages.add(message);
  }

  @override
  Future<String> evaluateScript(int sessionId, String script, {int requestId = 0}) async {
    _sessions[sessionId]?.evaluatedScripts.add(script);
    final eval = scriptEvaluator;
    if (eval != null) {
      return await eval(sessionId, script, requestId);
    }
    return 'undefined';
  }

  @override
  void cancelEvaluateScript(int requestId) {
    cancelledRequestIds.add(requestId);
  }

  @override
  bool canGoBack(int sessionId) => _sessions[sessionId]?.canGoBack ?? false;

  @override
  bool canGoForward(int sessionId) => _sessions[sessionId]?.canGoForward ?? false;

  @override
  String? liveUrl(int sessionId) => _sessions[sessionId]?.currentUrl;

  @override
  void attachView(int sessionId, Object viewToken, {required bool scrollable}) {
    final s = _sessions[sessionId];
    if (s == null) return;
    s.attachedViewToken = viewToken;
    s.scrollable = scrollable;
  }

  @override
  void detachView(int sessionId, Object viewToken) {
    final s = _sessions[sessionId];
    if (s != null && identical(s.attachedViewToken, viewToken)) {
      s.attachedViewToken = null;
    }
  }

  @override
  void dispose() {
    _sessions.clear();
  }

  /// Simulates a link/redirect navigation policy check from the hosted page.
  bool simulateNavigationRequest(int sessionId, String url) =>
      _callbacks?.shouldAllowNavigation(sessionId, url) ?? false;

  void simulateLoadStart(int sessionId, String url) =>
      _callbacks?.onNavigationStarted(sessionId, url);

  void simulateProgress(int sessionId, int progressBps) =>
      _callbacks?.onProgressChanged(sessionId, progressBps);

  void simulateLoadEnd(int sessionId, String url) {
    final s = _sessions[sessionId];
    _callbacks?.onNavigationFinished(
      sessionId,
      url,
      canGoBack: s?.canGoBack ?? false,
      canGoForward: s?.canGoForward ?? false,
    );
  }

  void simulateError(int sessionId, int code, String message, {bool isMainFrame = true}) =>
      _callbacks?.onNavigationError(sessionId, code, message, isMainFrame: isMainFrame);

  void simulatePageMessage(int sessionId, String body) =>
      _callbacks?.onScriptMessage(sessionId, body);

  void _pushHistory(InMemoryWebViewSession s, String url) {
    if (s.historyIndex >= 0 && s.historyIndex + 1 < s.history.length) {
      s.history.removeRange(s.historyIndex + 1, s.history.length);
    }
    s.history.add(url);
    s.historyIndex = s.history.length - 1;
  }

  void _completeCycle(InMemoryWebViewSession s, String url) {
    _callbacks?.onNavigationStarted(s.sessionId, url);
    _callbacks?.onProgressChanged(s.sessionId, 5000);
    _callbacks?.onNavigationFinished(
      s.sessionId,
      url,
      canGoBack: s.canGoBack,
      canGoForward: s.canGoForward,
    );
  }
}
