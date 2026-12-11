/// Surface-scoped Direct-FFI WebView control plane ([HybridWebViewHost], `interface_id = 0x001B`)
/// enforcing single-source [NvWebviewUrlPolicy], anti-oracle `NOT_FOUND` ownership, race-free async
/// `evaluateScript` cancellation tombstones, 1-to-1 view mounting, and push-event delivery.
library;

import 'dart:async';
import 'dart:collection';
import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'platform_backend.dart';
import 'surface.dart';
import 'url_policy.dart';
import 'webview_hybrid.generated.dart';

final class _WebViewSession {
  _WebViewSession({
    required this.sessionId,
    required this.ownerSurfaceId,
    required this.ownerReloadGen,
    required this.allowsBackForward,
    required this.javascriptEnabled,
    required this.dataPartition,
    required this.ephemeral,
    required this.lastRequestedUrl,
  });

  final int sessionId;
  final int ownerSurfaceId;
  final int ownerReloadGen;
  bool allowsBackForward;
  final bool javascriptEnabled;
  final String? dataPartition;
  final bool ephemeral;
  String lastRequestedUrl;
  bool isLoading = false;
  int progressBps = 0;
  bool closed = false;
  Object? mountedViewToken;
  bool scrollable = true;

  NvSurfaceToken get ownerToken => nvSurfaceToken(surfaceId: ownerSurfaceId, reloadGen: ownerReloadGen);

  bool matchesSurface(NvSurfaceToken caller) => nvWebViewSurfaceMatches(ownerSurfaceId, ownerReloadGen, caller);
}

final class _PendingEval {
  _PendingEval(this.sessionId, this.completer);

  final int sessionId;
  final Completer<String> completer;
}

/// Surface-scoped Direct-FFI WebView control-plane host matching Apple & Android leaf semantics.
final class NvWebViewHost extends HybridWebViewHost implements NvWebViewPlatformCallbacks {
  NvWebViewHost({
    NvWebViewPlatformBackend? backend,
    NvWebViewEventSink? eventSink,
  })  : _backend = backend ?? const UnsupportedWebViewBackend(),
        _eventSink = eventSink {
    _backend.attachCallbacks(this);
  }

  static const int maxCancelTombstones = 256;

  NvWebViewPlatformBackend _backend;
  NvWebViewEventSink? _eventSink;
  NvDirectEventSink? _directEventSink;
  final LinkedHashMap<int, _WebViewSession> _sessions = LinkedHashMap<int, _WebViewSession>();
  final Map<int, _PendingEval> _pendingEvals = <int, _PendingEval>{};
  final LinkedHashSet<int> _cancelTombstones = LinkedHashSet<int>();
  final NvSessionIdAllocator _sessionIds = NvSessionIdAllocator();
  int _nextImplicitRequestId = -1;
  bool _disposed = false;

  NvWebViewPlatformBackend get backend => _backend;

  set backend(NvWebViewPlatformBackend value) {
    if (identical(value, _backend)) return;
    if (_disposed) {
      throw StateError('Cannot replace backend on a disposed NvWebViewHost');
    }
    if (_sessions.isNotEmpty) {
      throw StateError('Cannot replace backend while ${_sessions.length} WebView session(s) are active');
    }
    _backend.attachCallbacks(null);
    _backend = value;
    _backend.attachCallbacks(this);
  }

  void setEventSink(NvWebViewEventSink? sink) {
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

  bool isSessionAttached(int sessionId) => _sessions[sessionId]?.mountedViewToken != null;

  /// Returns `true` when [sessionId] is live and currently mounted by [viewToken].
  bool isViewAttached(int sessionId, Object viewToken) {
    final s = _sessions[sessionId];
    return s != null && !s.closed && identical(s.mountedViewToken, viewToken);
  }

  _WebViewSession _requireSession(NvSurfaceToken surface, int sessionId) {
    final s = _sessions[sessionId];
    if (s == null || s.closed || !s.matchesSurface(surface)) {
      throw DirectException(ModStatus.notFound.code, 'unknown WebView session $sessionId');
    }
    return s;
  }

  @override
  WebViewCapabilities capabilities(NvSurfaceToken surface) => _backend.capabilities();

  @override
  int createSession(NvSurfaceToken surface, WebViewConfig config) {
    if (_disposed) {
      throw DirectException(ModStatus.nullHandle.code, 'WebView host is disposed');
    }
    final String? validatedInitial;
    if (config.initialUrl.isEmpty) {
      validatedInitial = null;
    } else {
      validatedInitial = NvWebviewUrlPolicy.validateUrl(config.initialUrl);
      if (validatedInitial == null) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid initial WebView URL');
      }
    }
    final String? validatedPartition;
    if (config.dataPartition == null) {
      validatedPartition = null;
    } else {
      validatedPartition = NvWebviewUrlPolicy.validateDataPartition(config.dataPartition!);
      if (validatedPartition == null) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid WebView data_partition');
      }
    }
    final canonical = nvCanonicalWebViewSurface(surface);
    final sid = _sessionIds.allocate(_sessions.containsKey);
    final session = _WebViewSession(
      sessionId: sid,
      ownerSurfaceId: canonical.surfaceId,
      ownerReloadGen: canonical.reloadGen,
      allowsBackForward: config.allowsBackForward,
      javascriptEnabled: config.javascriptEnabled,
      dataPartition: validatedPartition,
      ephemeral: config.ephemeral,
      lastRequestedUrl: validatedInitial ?? '',
    );
    _sessions[sid] = session;
    try {
      _backend.createSession(sid, config, validatedInitial);
    } on Object {
      _sessions.remove(sid);
      session.closed = true;
      rethrow;
    }
    return sid;
  }

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    _sessions.remove(sessionId);
    _teardownSession(s);
    _cancelPendingForSession(sessionId);
  }

  @override
  void navigate(NvSurfaceToken surface, int sessionId, String url) {
    final s = _requireSession(surface, sessionId);
    final trimmed = NvWebviewUrlPolicy.validateUrl(url);
    if (trimmed == null) {
      throw DirectException(ModStatus.invalidArg.code, 'blocked WebView URL');
    }
    s.lastRequestedUrl = trimmed;
    _backend.navigate(sessionId, trimmed);
  }

  @override
  void loadHtml(NvSurfaceToken surface, int sessionId, String html, String? baseUrl) {
    final s = _requireSession(surface, sessionId);
    final String? trimmedBase;
    if (baseUrl == null || baseUrl.isEmpty) {
      trimmedBase = null;
    } else {
      trimmedBase = NvWebviewUrlPolicy.validateUrl(baseUrl);
      if (trimmedBase == null) {
        throw DirectException(ModStatus.invalidArg.code, 'blocked WebView baseUrl');
      }
    }
    s.lastRequestedUrl = trimmedBase ?? 'about:blank';
    _backend.loadHtml(sessionId, html, trimmedBase);
  }

  @override
  void reload(NvSurfaceToken surface, int sessionId) {
    _requireSession(surface, sessionId);
    _backend.reload(sessionId);
  }

  @override
  void stopLoading(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    s.isLoading = false;
    _backend.stopLoading(sessionId);
  }

  @override
  void goBack(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    if (!s.allowsBackForward) {
      throw DirectException(ModStatus.permissionDenied.code, 'back/forward disabled');
    }
    _backend.goBack(sessionId);
  }

  @override
  void goForward(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    if (!s.allowsBackForward) {
      throw DirectException(ModStatus.permissionDenied.code, 'back/forward disabled');
    }
    _backend.goForward(sessionId);
  }

  @override
  void setAllowsBackForward(NvSurfaceToken surface, int sessionId, bool enabled) {
    final s = _requireSession(surface, sessionId);
    s.allowsBackForward = enabled;
    _backend.setAllowsBackForward(sessionId, enabled);
  }

  @override
  WebViewNavigationState navigationState(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    return WebViewNavigationState(
      progressBps: s.progressBps,
      canGoBack: s.allowsBackForward && _backend.canGoBack(sessionId),
      canGoForward: s.allowsBackForward && _backend.canGoForward(sessionId),
      isLoading: s.isLoading,
      attached: s.mountedViewToken != null,
    );
  }

  @override
  String currentUrl(NvSurfaceToken surface, int sessionId) {
    final s = _requireSession(surface, sessionId);
    final live = _backend.liveUrl(sessionId);
    return (live != null && live.isNotEmpty) ? live : s.lastRequestedUrl;
  }

  @override
  void postMessage(NvSurfaceToken surface, int sessionId, String message) {
    final s = _requireSession(surface, sessionId);
    NvWebviewUrlPolicy.validateMessageBody(message);
    if (!s.javascriptEnabled) {
      throw DirectException(ModStatus.permissionDenied.code, 'JavaScript disabled');
    }
    _backend.postMessage(sessionId, message);
  }

  @override
  Future<String> evaluateScript(
    NvSurfaceToken surface,
    int sessionId,
    String script, {
    int requestId = 0,
  }) {
    final effectiveReqId = requestId != 0 ? requestId : _nextImplicitRequestId--;
    if (requestId != 0 && _consumeCancelTombstone(requestId)) {
      return Future<String>.error(
        DirectException(ModStatus.cancelled.code, 'evaluateScript $requestId cancelled'),
      );
    }
    final _WebViewSession s;
    try {
      s = _requireSession(surface, sessionId);
    } on DirectException catch (e) {
      return Future<String>.error(e);
    }
    if (!s.javascriptEnabled) {
      return Future<String>.error(
        DirectException(ModStatus.permissionDenied.code, 'JavaScript disabled'),
      );
    }

    final completer = Completer<String>();
    final entry = _PendingEval(sessionId, completer);
    final superseded = _pendingEvals[effectiveReqId];
    _pendingEvals[effectiveReqId] = entry;
    if (superseded != null) {
      _backend.cancelEvaluateScript(effectiveReqId);
      if (!superseded.completer.isCompleted) {
        superseded.completer.completeError(
          DirectException(ModStatus.cancelled.code, 'evaluateScript $effectiveReqId superseded'),
        );
      }
    }

    Future<String>.sync(() => _backend.evaluateScript(sessionId, script, requestId: effectiveReqId)).then(
      (result) {
        if (identical(_pendingEvals[effectiveReqId], entry)) {
          _pendingEvals.remove(effectiveReqId);
          if (!completer.isCompleted) completer.complete(result);
        }
      },
      onError: (Object error, StackTrace stackTrace) {
        if (identical(_pendingEvals[effectiveReqId], entry)) {
          _pendingEvals.remove(effectiveReqId);
          if (!completer.isCompleted) {
            if (error is DirectException) {
              completer.completeError(error, stackTrace);
            } else {
              completer.completeError(
                DirectException(ModStatus.internalError.code, 'evaluateScript failed: $error'),
                stackTrace,
              );
            }
          }
        }
      },
    );
    return completer.future;
  }

  @override
  void cancel(int requestId) {
    if (_disposed || requestId == 0) return;
    final pending = _pendingEvals.remove(requestId);
    if (pending != null) {
      _backend.cancelEvaluateScript(requestId);
      if (!pending.completer.isCompleted) {
        pending.completer.completeError(
          DirectException(ModStatus.cancelled.code, 'evaluateScript $requestId cancelled'),
        );
      }
      return;
    }
    _cancelTombstones.remove(requestId);
    _cancelTombstones.add(requestId);
    while (_cancelTombstones.length > maxCancelTombstones) {
      _cancelTombstones.remove(_cancelTombstones.first);
    }
  }

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {
    final canonical = nvCanonicalWebViewSurface(surface);
    if (canonical.surfaceId == 0) return;
    final doomed = _sessions.values
        .where((s) => s.ownerSurfaceId == canonical.surfaceId && s.ownerReloadGen == canonical.reloadGen)
        .toList(growable: false);
    for (final s in doomed) {
      _sessions.remove(s.sessionId);
      _teardownSession(s);
      _cancelPendingForSession(s.sessionId);
    }
  }

  /// Attaches [sessionId] to [viewToken] with 1-to-1 mount ownership and applies [scrollable].
  bool attachSessionView(int sessionId, Object viewToken, {required bool scrollable}) {
    if (sessionId <= 0) return false;
    final s = _sessions[sessionId];
    if (s == null || s.closed) return false;
    final prev = s.mountedViewToken;
    if (prev != null && !identical(prev, viewToken)) {
      return false;
    }
    s.mountedViewToken = viewToken;
    s.scrollable = scrollable;
    _backend.attachView(sessionId, viewToken, scrollable: scrollable);
    return true;
  }

  /// Updates scrollability for [sessionId] when currently mounted by [viewToken].
  void setSessionScrollable(int sessionId, Object viewToken, bool scrollable) {
    if (sessionId <= 0) return;
    final s = _sessions[sessionId];
    if (s == null || s.closed || !identical(s.mountedViewToken, viewToken)) return;
    if (s.scrollable == scrollable) return;
    s.scrollable = scrollable;
    _backend.setScrollable(sessionId, scrollable);
  }

  /// Detaches [sessionId] from [viewToken] without destroying the session.
  void detachSessionView(int sessionId, Object viewToken) {
    if (sessionId <= 0) return;
    final s = _sessions[sessionId];
    if (s == null || !identical(s.mountedViewToken, viewToken)) return;
    s.mountedViewToken = null;
    if (!s.closed) {
      _backend.detachView(sessionId, viewToken);
    }
  }

  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _cancelAllPending();
    final live = _sessions.values.toList(growable: false);
    _sessions.clear();
    for (final s in live) {
      _teardownSession(s);
    }
    _backend.attachCallbacks(null);
    _backend.dispose();
    _eventSink = null;
    _directEventSink = null;
  }

  @override
  bool shouldAllowNavigation(int sessionId, String url) {
    final s = _sessions[sessionId];
    if (s == null || s.closed) return false;
    return NvWebviewUrlPolicy.isSafeUrl(url);
  }

  @override
  void onNavigationStarted(int sessionId, String url) {
    final s = _sessions[sessionId];
    if (s == null || s.closed) return;
    s.isLoading = true;
    s.progressBps = 0;
    final effective = url.isNotEmpty ? url : s.lastRequestedUrl;
    if (effective.isNotEmpty) s.lastRequestedUrl = effective;
    _emitLoadStart(s, effective);
  }

  @override
  void onProgressChanged(int sessionId, int progressBps) {
    final s = _sessions[sessionId];
    if (s == null || s.closed) return;
    s.progressBps = progressBps.clamp(0, 10000);
  }

  @override
  void onNavigationFinished(
    int sessionId,
    String url, {
    required bool canGoBack,
    required bool canGoForward,
  }) {
    final s = _sessions[sessionId];
    if (s == null || s.closed) return;
    s.isLoading = false;
    s.progressBps = 10000;
    final effective = url.isNotEmpty ? url : s.lastRequestedUrl;
    if (effective.isNotEmpty) s.lastRequestedUrl = effective;
    _emitLoadEnd(
      s,
      effective,
      s.allowsBackForward && canGoBack,
      s.allowsBackForward && canGoForward,
    );
  }

  @override
  void onNavigationError(int sessionId, int code, String message, {bool isMainFrame = true}) {
    final s = _sessions[sessionId];
    if (s == null || s.closed || !isMainFrame) return;
    s.isLoading = false;
    final effectiveMsg = message.isNotEmpty ? message : 'WebView navigation failed';
    _emitError(s, code, effectiveMsg);
  }

  @override
  void onScriptMessage(int sessionId, String body) {
    final s = _sessions[sessionId];
    if (s == null || s.closed || !s.javascriptEnabled) return;
    final clamped = NvWebviewUrlPolicy.clampMessageBody(body);
    _emitMessage(s, clamped);
  }

  void _teardownSession(_WebViewSession s) {
    if (s.closed) return;
    s.closed = true;
    s.isLoading = false;
    final view = s.mountedViewToken;
    s.mountedViewToken = null;
    if (view != null) {
      _backend.detachView(s.sessionId, view);
    }
    _backend.destroySession(s.sessionId);
  }

  bool _consumeCancelTombstone(int requestId) => _cancelTombstones.remove(requestId);

  void _cancelPendingForSession(int sessionId) {
    final doomedIds = <int>[];
    _pendingEvals.forEach((reqId, entry) {
      if (entry.sessionId == sessionId) doomedIds.add(reqId);
    });
    for (final reqId in doomedIds) {
      final entry = _pendingEvals.remove(reqId);
      if (entry != null) {
        _backend.cancelEvaluateScript(reqId);
        if (!entry.completer.isCompleted) {
          entry.completer.completeError(
            DirectException(ModStatus.cancelled.code, 'WebView session $sessionId closed'),
          );
        }
      }
    }
  }

  void _cancelAllPending() {
    final entries = _pendingEvals.entries.toList(growable: false);
    _pendingEvals.clear();
    _cancelTombstones.clear();
    for (final e in entries) {
      _backend.cancelEvaluateScript(e.key);
      if (!e.value.completer.isCompleted) {
        e.value.completer.completeError(
          DirectException(ModStatus.cancelled.code, 'WebView host disposed'),
        );
      }
    }
  }

  void _emitLoadStart(_WebViewSession s, String url) {
    final token = s.ownerToken;
    _eventSink?.onLoadStart(token, s.sessionId, url);
    if (_disposed || s.closed) return;
    final direct = _directEventSink;
    if (s.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitWebViewLoadStart(direct, token, WebViewLoadStartEvent(sessionId: s.sessionId, url: url));
    }
  }

  void _emitLoadEnd(_WebViewSession s, String url, bool canGoBack, bool canGoForward) {
    final token = s.ownerToken;
    _eventSink?.onLoadEnd(token, s.sessionId, url, canGoBack, canGoForward);
    if (_disposed || s.closed) return;
    final direct = _directEventSink;
    if (s.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitWebViewLoadEnd(
        direct,
        token,
        WebViewLoadEndEvent(
          sessionId: s.sessionId,
          url: url,
          canGoBack: canGoBack,
          canGoForward: canGoForward,
        ),
      );
    }
  }

  void _emitError(_WebViewSession s, int code, String message) {
    final token = s.ownerToken;
    _eventSink?.onError(token, s.sessionId, code, message);
    if (_disposed || s.closed) return;
    final direct = _directEventSink;
    if (s.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitWebViewError(direct, token, WebViewErrorEvent(sessionId: s.sessionId, code: code, message: message));
    }
  }

  void _emitMessage(_WebViewSession s, String body) {
    final token = s.ownerToken;
    _eventSink?.onMessage(token, s.sessionId, body);
    if (_disposed || s.closed) return;
    final direct = _directEventSink;
    if (s.ownerSurfaceId != 0 && direct != null && direct.emitFn != ffi.nullptr) {
      emitWebViewMessage(direct, token, WebViewMessageEvent(sessionId: s.sessionId, body: body));
    }
  }
}
