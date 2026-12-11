/// Testable web-safe ChangeNotifier controller exercising `FlutterWebViewChannelBackend`,
/// `InMemoryWebViewBackend`, and single-source `NvWebviewUrlPolicy`.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_flutter/web.dart';

import 'presets.dart';
import 'types.dart';

/// Drives WebView session lifecycle, navigation, script bridge, and policy rejection probes
/// over `NvWebViewPlatformBackend` cleanly across mobile, desktop, and Flutter Web.
final class WebViewShowcaseController extends ChangeNotifier implements NvWebViewPlatformCallbacks {
  WebViewShowcaseController({
    WebViewBackendMode initialMode = WebViewBackendMode.nativeChannel,
    NvWebViewPlatformBackend? customBackend,
  }) : _mode = customBackend is InMemoryWebViewBackend ? WebViewBackendMode.inMemory : initialMode {
    _backend = customBackend ?? _createBackendForMode(_mode);
    _backend.attachCallbacks(this);
    _capabilities = _backend.capabilities();
  }

  static const int maxEventLogEntries = 80;

  late NvWebViewPlatformBackend _backend;
  final NvSessionIdAllocator _sessionIds = NvSessionIdAllocator();
  final Set<int> _activeSessionIds = <int>{};
  WebViewBackendMode _mode;
  WebViewCapabilities? _capabilities;
  int _sessionId = 0;
  bool _allowsBackForward = true;
  bool _javascriptEnabled = true;
  bool _scrollable = true;
  bool _isLoading = false;
  int _progressBps = 0;
  Object? _mountedViewToken;
  WebViewNavigationState? _navigationState;
  String _lastRequestedUrl = '';
  String _currentUrl = '';
  String? _loadedHtmlPreview;
  String? _lastEvalResult;
  bool _isEvaluating = false;
  int? _pendingEvalRequestId;
  bool _postFrameNotifyScheduled = false;
  int _postedMessageCount = 0;
  int _receivedMessageCount = 0;
  String? _lastPostedMessage;
  String? _lastPageMessage;
  String _lastOperation = 'Idle';
  String? _lastError;
  int _nextRequestId = 1;
  int _nextEventId = 1;
  bool _disposed = false;
  final List<LogEventEntry> _events = <LogEventEntry>[];

  NvWebViewPlatformBackend get backend => _backend;
  WebViewBackendMode get mode => _mode;
  bool get usesNativePlatformView => _backend is FlutterWebViewChannelBackend;
  bool get isDisposed => _disposed;
  int get activeSessionCount => _activeSessionIds.length;
  WebViewCapabilities? get capabilities => _capabilities;
  int get sessionId => _sessionId;
  bool get allowsBackForward => _allowsBackForward;
  bool get scrollable => _scrollable;
  WebViewNavigationState? get navigationState => _navigationState;
  String get currentUrl => _currentUrl;
  String? get loadedHtmlPreview => _loadedHtmlPreview;
  String? get lastEvalResult => _lastEvalResult;
  bool get isEvaluating => _isEvaluating;
  int get postedMessageCount => _postedMessageCount;
  int get receivedMessageCount => _receivedMessageCount;
  String? get lastPostedMessage => _lastPostedMessage;
  String? get lastPageMessage => _lastPageMessage;
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;
  List<LogEventEntry> get events => List<LogEventEntry>.unmodifiable(_events);

  NvWebViewPlatformBackend _createBackendForMode(WebViewBackendMode mode) => switch (mode) {
        WebViewBackendMode.nativeChannel => FlutterWebViewChannelBackend(),
        WebViewBackendMode.inMemory => InMemoryWebViewBackend(scriptEvaluator: _evalInMemory),
      };

  String _evalInMemory(int sid, String script, int requestId) {
    final trimmed = script.trim();
    if (trimmed == 'document.title') {
      final html = _loadedHtmlPreview ?? '';
      if (html.contains(DemoHtml.secondaryTitle)) return DemoHtml.secondaryTitle;
      if (html.contains(DemoHtml.interactiveTitle)) return DemoHtml.interactiveTitle;
      return _currentUrl.isEmpty ? 'about:blank' : _currentUrl;
    }
    if (trimmed == 'window.__nvLastMessage') return _lastPostedMessage ?? '';
    if (trimmed == 'location.href') return _currentUrl;
    return 'eval(session#$sid): $trimmed';
  }

  Future<void> switchBackendMode(WebViewBackendMode nextMode) async {
    if (_disposed || _mode == nextMode) return;
    if (_sessionId != 0) closeSession();
    _backend.attachCallbacks(null);
    _backend.dispose();
    _mode = nextMode;
    _backend = _createBackendForMode(nextMode);
    _backend.attachCallbacks(this);
    _capabilities = _backend.capabilities();
    _lastError = null;
    _lastOperation = 'Switched to ${nextMode.label}';
    _appendLog(LogEventKind.control, 'backend', nextMode.label);
    if (nextMode == WebViewBackendMode.nativeChannel) {
      await queryCapabilities();
    } else {
      _notifySafe();
    }
  }

  Future<void> queryCapabilities() async {
    if (_disposed) return;
    final backend = _backend;
    if (backend is FlutterWebViewChannelBackend) {
      try {
        await backend.refreshCapabilities();
      } on Object catch (e) {
        if (_disposed || !identical(_backend, backend)) return;
        _capabilities = backend.capabilities();
        _recordError('capabilities', e);
        return;
      }
      if (_disposed || !identical(_backend, backend)) return;
    }
    _runGuarded('capabilities', () {
      final caps = backend.capabilities();
      _capabilities = caps;
      _lastError = null;
      _lastOperation = 'Queried capabilities';
      _appendLog(
        LogEventKind.control,
        'capabilities',
        'supported=${caps.supported} eval=${caps.supportsEvaluateScript} '
            'postMsg=${caps.supportsPostMessage} history=${caps.supportsHistoryQuery} '
            'loadHtml=${caps.supportsLoadHtml}',
      );
      _notifySafe();
    });
  }

  int? createSession({
    String initialUrl = '',
    bool? allowsBackForward,
    bool javascriptEnabled = true,
  }) {
    final allowBF = allowsBackForward ?? _allowsBackForward;
    final String? validatedInitial;
    if (initialUrl.isEmpty) {
      validatedInitial = null;
    } else {
      validatedInitial = NvWebviewUrlPolicy.validateUrl(initialUrl);
      if (validatedInitial == null) {
        _recordError('createSession', DirectException(ModStatus.invalidArg.code, 'invalid initial URL'));
        return null;
      }
    }
    final config = WebViewConfig(
      initialUrl: initialUrl,
      allowsBackForward: allowBF,
      javascriptEnabled: javascriptEnabled,
      userAgent: null,
      dataPartition: null,
      ephemeral: false,
    );
    final created = _sessionIds.allocate(_activeSessionIds.contains);
    final previous = _sessionId;
    final prevAllowsBackForward = _allowsBackForward;
    final prevJavascriptEnabled = _javascriptEnabled;
    final prevIsLoading = _isLoading;
    final prevProgressBps = _progressBps;
    final prevLastRequestedUrl = _lastRequestedUrl;
    final prevLastError = _lastError;

    // Bind session ID and options before invoking the backend so synchronous initial-URL
    // lifecycle callbacks emitted inside createSession() are captured rather than dropped.
    _sessionId = created;
    _allowsBackForward = allowBF;
    _javascriptEnabled = javascriptEnabled;
    _isLoading = false;
    _progressBps = validatedInitial == null ? 0 : 10000;
    _lastRequestedUrl = validatedInitial ?? '';
    _lastError = null;
    try {
      _backend.createSession(created, config, validatedInitial);
    } on Object catch (e) {
      _sessionId = previous;
      _allowsBackForward = prevAllowsBackForward;
      _javascriptEnabled = prevJavascriptEnabled;
      _isLoading = prevIsLoading;
      _progressBps = prevProgressBps;
      _lastRequestedUrl = prevLastRequestedUrl;
      _lastError = prevLastError;
      _recordError('createSession', e);
      return null;
    }
    if (previous != 0) {
      _cancelPendingEvaluation();
      if (_mountedViewToken case final tok?) {
        _backend.detachView(previous, tok);
        _mountedViewToken = null;
      }
      _backend.destroySession(previous);
      _activeSessionIds.remove(previous);
    }
    _activeSessionIds.add(created);
    _loadedHtmlPreview = null;
    _lastEvalResult = null;
    _lastOperation = 'Created session #$created';
    _appendLog(
      LogEventKind.control,
      'createSession',
      'session #$created initialUrl=${initialUrl.isEmpty ? "(empty)" : initialUrl}',
    );
    refreshNavigationState(recordLog: false);
    return created;
  }

  void loadDemoHtml({bool secondary = false}) {
    if (!_requireActiveSession('loadHtml')) return;
    final html = secondary ? DemoHtml.secondaryDocument : DemoHtml.interactiveDocument;
    final baseUrl = secondary ? DemoHtml.secondaryBaseUrl : DemoHtml.defaultBaseUrl;
    final trimmedBase = NvWebviewUrlPolicy.validateUrl(baseUrl);
    if (trimmedBase == null) {
      _recordError('loadHtml', DirectException(ModStatus.invalidArg.code, 'blocked baseUrl'));
      return;
    }
    _runGuarded('loadHtml', () {
      _lastRequestedUrl = trimmedBase;
      _loadedHtmlPreview = html;
      _backend.loadHtml(_sessionId, html, trimmedBase);
      _lastError = null;
      _lastOperation = secondary ? 'Loaded secondary HTML' : 'Loaded interactive HTML';
      _appendLog(LogEventKind.control, 'loadHtml', 'session #$_sessionId base=$trimmedBase');
      refreshNavigationState(recordLog: false);
    });
  }

  void navigate(String url) {
    if (!_requireActiveSession('navigate')) return;
    final trimmed = NvWebviewUrlPolicy.validateUrl(url);
    if (trimmed == null) {
      _recordError('navigate', DirectException(ModStatus.invalidArg.code, 'blocked WebView URL'));
      return;
    }
    _runGuarded('navigate', () {
      _lastRequestedUrl = trimmed;
      _loadedHtmlPreview = null;
      _backend.navigate(_sessionId, trimmed);
      _lastError = null;
      _lastOperation = 'Navigated to $trimmed';
      _appendLog(LogEventKind.control, 'navigate', trimmed);
      refreshNavigationState(recordLog: false);
    });
  }

  void reload() => _runSessionOp('reload', 'Reloaded session #$_sessionId', () {
        _backend.reload(_sessionId);
      });

  void stopLoading() => _runSessionOp('stopLoading', 'Stopped loading', () {
        _isLoading = false;
        _backend.stopLoading(_sessionId);
      });

  void goBack() => _stepHistory(forward: false);

  void goForward() => _stepHistory(forward: true);

  void _stepHistory({required bool forward}) {
    final op = forward ? 'goForward' : 'goBack';
    if (!_requireActiveSession(op)) return;
    if (!_allowsBackForward) {
      _recordError(op, DirectException(ModStatus.permissionDenied.code, 'back/forward disabled'));
      return;
    }
    _runGuarded(op, () {
      if (forward) {
        _backend.goForward(_sessionId);
      } else {
        _backend.goBack(_sessionId);
      }
      _lastError = null;
      _lastOperation = forward ? 'Went forward' : 'Went back';
      _appendLog(LogEventKind.control, op, 'session #$_sessionId');
      refreshNavigationState(recordLog: false);
    });
  }

  void setAllowsBackForward(bool enabled) {
    if (_sessionId == 0) {
      _allowsBackForward = enabled;
      _lastError = null;
      _lastOperation = 'allowsBackForward = $enabled';
      _notifySafe();
      return;
    }
    _runGuarded('setAllowsBackForward', () {
      _allowsBackForward = enabled;
      _backend.setAllowsBackForward(_sessionId, enabled);
      _lastError = null;
      _lastOperation = 'allowsBackForward = $enabled';
      _appendLog(LogEventKind.control, 'setAllowsBackForward', 'enabled=$enabled');
      refreshNavigationState(recordLog: false);
    });
  }

  void setScrollable(bool enabled) {
    _scrollable = enabled;
    if (_sessionId > 0 && _mountedViewToken != null) {
      _backend.setScrollable(_sessionId, enabled);
    }
    _lastOperation = 'scrollable = $enabled';
    _notifySafe();
  }

  bool attachSessionView(int sessionId, Object viewToken, {required bool scrollable}) {
    if (_disposed || sessionId <= 0 || sessionId != _sessionId) return false;
    if (_mountedViewToken != null && !identical(_mountedViewToken, viewToken)) return false;
    final wasAttached = _mountedViewToken != null;
    _mountedViewToken = viewToken;
    _scrollable = scrollable;
    _backend.attachView(sessionId, viewToken, scrollable: scrollable);
    _refreshStateQuietly();
    if (!wasAttached) {
      _schedulePostFrameNotify();
    }
    return true;
  }

  void setSessionScrollable(int sessionId, Object viewToken, bool scrollable) {
    if (_disposed || sessionId != _sessionId || !identical(_mountedViewToken, viewToken)) return;
    if (_scrollable == scrollable) return;
    _scrollable = scrollable;
    _backend.setScrollable(sessionId, scrollable);
  }

  void detachSessionView(int sessionId, Object viewToken) {
    if (_disposed || sessionId != _sessionId || !identical(_mountedViewToken, viewToken)) return;
    _mountedViewToken = null;
    _backend.detachView(sessionId, viewToken);
    _refreshStateQuietly();
    _schedulePostFrameNotify();
  }

  void refreshNavigationState({bool recordLog = true}) {
    if (_sessionId == 0) {
      _navigationState = null;
      _currentUrl = '';
      _notifySafe();
      return;
    }
    _refreshStateQuietly();
    if (recordLog && _navigationState != null) {
      final nav = _navigationState!;
      _lastError = null;
      _lastOperation = 'Refreshed state';
      _appendLog(
        LogEventKind.control,
        'navigationState',
        'url=$_currentUrl progress=${nav.progressBps}bps back=${nav.canGoBack} '
            'fwd=${nav.canGoForward} attached=${nav.attached}',
      );
    }
    _notifySafe();
  }

  void postMessage(String message) {
    if (!_requireActiveSession('postMessage')) return;
    _runGuarded('postMessage', () {
      NvWebviewUrlPolicy.validateMessageBody(message);
      if (!_javascriptEnabled) {
        throw DirectException(ModStatus.permissionDenied.code, 'JavaScript disabled');
      }
      _backend.postMessage(_sessionId, message);
      _postedMessageCount += 1;
      _lastPostedMessage = message;
      _lastError = null;
      _lastOperation = 'Posted message';
      _appendLog(LogEventKind.control, 'postMessage', message);
      _notifySafe();
    });
  }

  Future<void> evaluateScript(String script) async {
    if (!_requireActiveSession('evaluateScript')) return;
    if (!_javascriptEnabled) {
      _recordError('evaluateScript', DirectException(ModStatus.permissionDenied.code, 'JS disabled'));
      return;
    }
    _cancelPendingEvaluation();
    final targetSession = _sessionId;
    final backend = _backend;
    final reqId = _nextRequestId++;
    _pendingEvalRequestId = reqId;
    _isEvaluating = true;
    _lastOperation = 'Evaluating script...';
    _notifySafe();
    try {
      final result = await backend.evaluateScript(targetSession, script, requestId: reqId);
      if (_disposed ||
          !identical(_backend, backend) ||
          _sessionId != targetSession ||
          _pendingEvalRequestId != reqId) {
        return;
      }
      _pendingEvalRequestId = null;
      _isEvaluating = false;
      _lastEvalResult = result;
      _lastError = null;
      _lastOperation = 'Evaluated script';
      _appendLog(LogEventKind.control, 'evaluateScript', '$script => $result');
      _notifySafe();
    } on Object catch (e) {
      if (_disposed ||
          !identical(_backend, backend) ||
          _sessionId != targetSession ||
          _pendingEvalRequestId != reqId) {
        return;
      }
      _pendingEvalRequestId = null;
      _isEvaluating = false;
      _recordError('evaluateScript', e);
    }
  }

  void simulatePageMessage(String body) {
    if (!_requireActiveSession('simulatePageMessage')) return;
    final backend = _backend;
    if (backend is InMemoryWebViewBackend) {
      backend.simulatePageMessage(_sessionId, body);
    }
  }

  void runSecurityProbe(SecurityProbe probe) {
    if (_sessionId == 0) {
      createSession(initialUrl: probe.url);
      return;
    }
    if (NvWebviewUrlPolicy.validateUrl(probe.url) == null) {
      _recordError('probe(${probe.label})', DirectException(ModStatus.invalidArg.code, 'blocked URL'));
      return;
    }
    _lastError = 'Unexpectedly allowed ${probe.label}';
    _notifySafe();
  }

  void closeSession() {
    if (!_requireActiveSession('closeSession')) return;
    _cancelPendingEvaluation();
    final closingId = _sessionId;
    if (_mountedViewToken case final tok?) {
      _backend.detachView(closingId, tok);
      _mountedViewToken = null;
    }
    _backend.destroySession(closingId);
    _activeSessionIds.remove(closingId);
    _sessionId = 0;
    _isLoading = false;
    _progressBps = 0;
    _navigationState = null;
    _lastRequestedUrl = '';
    _currentUrl = '';
    _loadedHtmlPreview = null;
    _lastEvalResult = null;
    _isEvaluating = false;
    _lastError = null;
    _lastOperation = 'Closed session #$closingId';
    _appendLog(LogEventKind.control, 'closeSession', 'session #$closingId');
    _notifySafe();
  }

  void clearEvents() {
    _events.clear();
    _lastError = null;
    _lastOperation = 'Cleared event log';
    _notifySafe();
  }

  @override
  bool shouldAllowNavigation(int sessionId, String url) =>
      sessionId == _sessionId && NvWebviewUrlPolicy.isSafeUrl(url);

  @override
  void onNavigationStarted(int sessionId, String url) {
    if (sessionId != _sessionId) return;
    _isLoading = true;
    _progressBps = 0;
    final effective = url.isNotEmpty ? url : _lastRequestedUrl;
    if (effective.isNotEmpty) _lastRequestedUrl = effective;
    _appendLog(LogEventKind.loadStart, 'loadStart #$sessionId', effective);
    _refreshStateQuietly();
    _notifySafe();
  }

  @override
  void onProgressChanged(int sessionId, int progressBps) {
    if (sessionId != _sessionId) return;
    _progressBps = progressBps.clamp(0, 10000);
    _refreshStateQuietly();
    _notifySafe();
  }

  @override
  void onNavigationFinished(
    int sessionId,
    String url, {
    required bool canGoBack,
    required bool canGoForward,
  }) {
    if (sessionId != _sessionId) return;
    _isLoading = false;
    _progressBps = 10000;
    final effective = url.isNotEmpty ? url : _lastRequestedUrl;
    if (effective.isNotEmpty) _lastRequestedUrl = effective;
    final back = _allowsBackForward && canGoBack;
    final fwd = _allowsBackForward && canGoForward;
    _appendLog(LogEventKind.loadEnd, 'loadEnd #$sessionId', '$effective (back=$back, fwd=$fwd)');
    _refreshStateQuietly();
    _notifySafe();
  }

  @override
  void onNavigationError(int sessionId, int code, String message, {bool isMainFrame = true}) {
    if (sessionId != _sessionId || !isMainFrame) return;
    _isLoading = false;
    final effectiveMsg = message.isNotEmpty ? message : 'WebView navigation failed';
    _appendLog(LogEventKind.error, 'error #$sessionId ($code)', effectiveMsg);
    _lastError = 'Navigation error ($code): $effectiveMsg';
    _refreshStateQuietly();
    _notifySafe();
  }

  @override
  void onScriptMessage(int sessionId, String body) {
    if (sessionId != _sessionId || !_javascriptEnabled) return;
    final clamped = NvWebviewUrlPolicy.clampMessageBody(body);
    _receivedMessageCount += 1;
    _lastPageMessage = clamped;
    _appendLog(LogEventKind.message, 'message #$sessionId', clamped);
    _notifySafe();
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _cancelPendingEvaluation();
    if (_sessionId != 0) {
      if (_mountedViewToken case final tok?) {
        _backend.detachView(_sessionId, tok);
        _mountedViewToken = null;
      }
      _backend.destroySession(_sessionId);
      _activeSessionIds.clear();
      _sessionId = 0;
    }
    _backend.attachCallbacks(null);
    _backend.dispose();
    super.dispose();
  }

  void _cancelPendingEvaluation() {
    final pending = _pendingEvalRequestId;
    if (pending == null) return;
    _pendingEvalRequestId = null;
    _isEvaluating = false;
    _backend.cancelEvaluateScript(pending);
  }

  void _schedulePostFrameNotify() {
    if (_disposed || _postFrameNotifyScheduled) return;
    _postFrameNotifyScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _postFrameNotifyScheduled = false;
      _notifySafe();
    });
  }

  void _runSessionOp(String op, String okLabel, VoidCallback body) {
    if (!_requireActiveSession(op)) return;
    _runGuarded(op, () {
      body();
      _lastError = null;
      _lastOperation = okLabel;
      _appendLog(LogEventKind.control, op, 'session #$_sessionId');
      refreshNavigationState(recordLog: false);
    });
  }

  void _runGuarded(String op, VoidCallback body) {
    try {
      body();
    } on Object catch (e) {
      _recordError(op, e);
    }
  }

  bool _requireActiveSession(String action) {
    if (_sessionId == 0) {
      _recordError(action, DirectException(ModStatus.notFound.code, 'no active WebView session'));
      return false;
    }
    return true;
  }

  void _refreshStateQuietly() {
    if (_sessionId == 0 || _disposed) return;
    final live = _backend.liveUrl(_sessionId);
    _currentUrl = (live != null && live.isNotEmpty) ? live : _lastRequestedUrl;
    _navigationState = WebViewNavigationState(
      progressBps: _progressBps,
      canGoBack: _allowsBackForward && _backend.canGoBack(_sessionId),
      canGoForward: _allowsBackForward && _backend.canGoForward(_sessionId),
      isLoading: _isLoading,
      attached: _mountedViewToken != null,
    );
  }

  void _recordError(String action, Object error) {
    final formatted = formatWebViewError(error);
    _lastError = '$action: $formatted';
    _lastOperation = '$action rejected';
    _appendLog(LogEventKind.rejected, action, formatted);
    _notifySafe();
  }

  void _appendLog(LogEventKind kind, String summary, String detail) {
    _events.insert(
      0,
      LogEventEntry(id: _nextEventId++, kind: kind, summary: summary, detail: detail),
    );
    if (_events.length > maxEventLogEntries) {
      _events.removeRange(maxEventLogEntries, _events.length);
    }
  }

  void _notifySafe() {
    if (!_disposed) notifyListeners();
  }
}
