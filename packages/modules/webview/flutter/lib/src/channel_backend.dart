/// Flutter [MethodChannel] bridge implementing [NvWebViewPlatformBackend] to coordinate
/// [NvWebViewHost] with native Apple `WKWebView` / Android `android.webkit.WebView` platform views.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_dart/web.dart';

/// Default Flutter MethodChannel name for the `nv.web_view` native platform bridge.
const String nvWebViewFlutterChannelName = 'io.github.nativeview.webview/flutter';

/// Registered Flutter PlatformView type id for `nv.web_view` (`UiKitView` / `AppKitView` / `AndroidView` / `HtmlElementView`).
const String nvWebViewPlatformViewType = 'io.github.nativeview.webview/platform_view';

const WebViewCapabilities _unsupportedWebViewCapabilities = WebViewCapabilities(
  supported: false,
  supportsEvaluateScript: false,
  supportsPostMessage: false,
  supportsHistoryQuery: false,
  supportsLoadHtml: false,
  reserved0: 0,
  reserved1: 0,
  reserved2: 0,
);

final class _ChannelSessionCache {
  String liveUrl = '';
  bool canGoBack = false;
  bool canGoForward = false;
}

/// Bridges [NvWebViewHost] over a Flutter [MethodChannel] to native OS WebView instances.
///
/// Capabilities default conservatively to unsupported until [refreshCapabilities] succeeds
/// against a registered native Flutter plugin (or [initialCapabilities] is supplied explicitly).
final class FlutterWebViewChannelBackend implements NvWebViewPlatformBackend {
  FlutterWebViewChannelBackend({
    MethodChannel? channel,
    WebViewCapabilities? initialCapabilities,
  })  : _channel = channel ?? const MethodChannel(nvWebViewFlutterChannelName),
        _capabilities = initialCapabilities ?? _unsupportedWebViewCapabilities {
    _channel.setMethodCallHandler(_onNativeCall);
  }

  final MethodChannel _channel;
  WebViewCapabilities _capabilities;
  NvWebViewPlatformCallbacks? _callbacks;
  final Map<int, _ChannelSessionCache> _cache = <int, _ChannelSessionCache>{};
  final NvViewIdRegistry _viewIds = NvViewIdRegistry();

  /// Maps a Flutter [PlatformException] (encoding `NV_<status>`) back to an exact [DirectException].
  static DirectException mapPlatformException(PlatformException e) => nvMapPlatformException(e);

  /// Maps a Flutter channel error ([MissingPluginException], [PlatformException], or generic)
  /// to a [DirectException].
  static DirectException mapChannelError(Object error) =>
      nvMapChannelError(error, pluginName: 'WebView');

  Future<void> refreshCapabilities() async {
    try {
      final raw = await _channel.invokeMapMethod<String, Object?>('capabilities');
      if (raw == null) {
        _capabilities = _unsupportedWebViewCapabilities;
        return;
      }
      _capabilities = WebViewCapabilities(
        supported: (raw['supported'] as bool?) ?? false,
        supportsEvaluateScript: (raw['supportsEvaluateScript'] as bool?) ?? false,
        supportsPostMessage: (raw['supportsPostMessage'] as bool?) ?? false,
        supportsHistoryQuery: (raw['supportsHistoryQuery'] as bool?) ?? false,
        supportsLoadHtml: (raw['supportsLoadHtml'] as bool?) ?? false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );
    } on MissingPluginException catch (e) {
      _capabilities = _unsupportedWebViewCapabilities;
      throw mapChannelError(e);
    } on PlatformException catch (e) {
      throw mapPlatformException(e);
    }
  }

  Future<Object?> _onNativeCall(MethodCall call) async {
    final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
    final sid = (args['sessionId'] as int?) ?? 0;
    switch (call.method) {
      case 'shouldAllowNavigation':
        final url = (args['url'] as String?) ?? '';
        return _callbacks?.shouldAllowNavigation(sid, url) ?? NvWebviewUrlPolicy.isSafeUrl(url);
      case 'onNavigationStarted':
        final url = (args['url'] as String?) ?? '';
        if (url.isNotEmpty) _cache[sid]?.liveUrl = url;
        _callbacks?.onNavigationStarted(sid, url);
      case 'onProgressChanged':
        final bps = (args['progressBps'] as int?) ?? 0;
        _callbacks?.onProgressChanged(sid, bps);
      case 'onNavigationFinished':
        final url = (args['url'] as String?) ?? '';
        final back = (args['canGoBack'] as bool?) ?? false;
        final fwd = (args['canGoForward'] as bool?) ?? false;
        final entry = _cache[sid];
        if (entry != null) {
          if (url.isNotEmpty) entry.liveUrl = url;
          entry.canGoBack = back;
          entry.canGoForward = fwd;
        }
        _callbacks?.onNavigationFinished(sid, url, canGoBack: back, canGoForward: fwd);
      case 'onNavigationError':
        final code = (args['code'] as int?) ?? ModStatus.internalError.code;
        final message = (args['message'] as String?) ?? 'WebView navigation failed';
        final isMainFrame = (args['isMainFrame'] as bool?) ?? true;
        _callbacks?.onNavigationError(sid, code, message, isMainFrame: isMainFrame);
      case 'onScriptMessage':
        final body = (args['body'] as String?) ?? '';
        _callbacks?.onScriptMessage(sid, body);
    }
    return null;
  }

  void _fireAndForget(
    String method,
    Map<String, Object?> args, {
    bool reportNavigationError = false,
  }) {
    unawaited(_channel.invokeMethod<void>(method, args).catchError((Object err) {
      if (!reportNavigationError) return;
      final sid = args['sessionId'];
      if (sid is int) {
        final mapped = mapChannelError(err);
        _callbacks?.onNavigationError(sid, mapped.statusCode, '$method failed: ${mapped.message}');
      }
    }));
  }

  @override
  void attachCallbacks(NvWebViewPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
  }

  @override
  WebViewCapabilities capabilities() => _capabilities;

  @override
  void createSession(int sessionId, WebViewConfig config, String? validatedInitialUrl) {
    _cache[sessionId] = _ChannelSessionCache()..liveUrl = validatedInitialUrl ?? '';
    _fireAndForget(
      'createSession',
      <String, Object?>{
        'sessionId': sessionId,
        'initialUrl': validatedInitialUrl ?? '',
        'allowsBackForward': config.allowsBackForward,
        'javascriptEnabled': config.javascriptEnabled,
        'userAgent': config.userAgent,
        'dataPartition': config.dataPartition,
        'ephemeral': config.ephemeral,
      },
      reportNavigationError: true,
    );
  }

  @override
  void destroySession(int sessionId) {
    _cache.remove(sessionId);
    _fireAndForget('destroySession', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void navigate(int sessionId, String validatedUrl) {
    _cache[sessionId]?.liveUrl = validatedUrl;
    _fireAndForget(
      'navigate',
      <String, Object?>{
        'sessionId': sessionId,
        'url': validatedUrl,
      },
      reportNavigationError: true,
    );
  }

  @override
  void loadHtml(int sessionId, String html, String? validatedBaseUrl) {
    _cache[sessionId]?.liveUrl = validatedBaseUrl ?? 'about:blank';
    _fireAndForget(
      'loadHtml',
      <String, Object?>{
        'sessionId': sessionId,
        'html': html,
        'baseUrl': validatedBaseUrl,
      },
      reportNavigationError: true,
    );
  }

  @override
  void reload(int sessionId) {
    _fireAndForget(
      'reload',
      <String, Object?>{'sessionId': sessionId},
      reportNavigationError: true,
    );
  }

  @override
  void stopLoading(int sessionId) {
    _fireAndForget('stopLoading', <String, Object?>{'sessionId': sessionId});
  }

  @override
  void goBack(int sessionId) {
    _fireAndForget(
      'goBack',
      <String, Object?>{'sessionId': sessionId},
      reportNavigationError: true,
    );
  }

  @override
  void goForward(int sessionId) {
    _fireAndForget(
      'goForward',
      <String, Object?>{'sessionId': sessionId},
      reportNavigationError: true,
    );
  }

  @override
  void setAllowsBackForward(int sessionId, bool enabled) {
    _fireAndForget('setAllowsBackForward', <String, Object?>{
      'sessionId': sessionId,
      'enabled': enabled,
    });
  }

  @override
  void setScrollable(int sessionId, bool scrollable) {
    _fireAndForget('setScrollable', <String, Object?>{
      'sessionId': sessionId,
      'scrollable': scrollable,
    });
  }

  @override
  void postMessage(int sessionId, String message) {
    _fireAndForget('postMessage', <String, Object?>{
      'sessionId': sessionId,
      'message': message,
    });
  }

  @override
  Future<String> evaluateScript(int sessionId, String script, {int requestId = 0}) async {
    try {
      final raw = await _channel.invokeMethod<String>('evaluateScript', <String, Object?>{
        'sessionId': sessionId,
        'script': script,
        'requestId': requestId,
      });
      return raw ?? 'undefined';
    } on MissingPluginException catch (e) {
      throw mapChannelError(e);
    } on PlatformException catch (e) {
      throw mapPlatformException(e);
    }
  }

  @override
  void cancelEvaluateScript(int requestId) {
    _fireAndForget('cancelEvaluateScript', <String, Object?>{'requestId': requestId});
  }

  @override
  bool canGoBack(int sessionId) => _cache[sessionId]?.canGoBack ?? false;

  @override
  bool canGoForward(int sessionId) => _cache[sessionId]?.canGoForward ?? false;

  @override
  String? liveUrl(int sessionId) => _cache[sessionId]?.liveUrl;

  @override
  void attachView(int sessionId, Object viewToken, {required bool scrollable}) {
    _fireAndForget('attachView', <String, Object?>{
      'sessionId': sessionId,
      'viewId': _viewIds.idFor(viewToken),
      'scrollable': scrollable,
    });
  }

  @override
  void detachView(int sessionId, Object viewToken) => _fireAndForget(
        'detachView',
        <String, Object?>{'sessionId': sessionId, 'viewId': _viewIds.takeId(viewToken)},
      );

  @override
  void dispose() {
    _channel.setMethodCallHandler(null);
    _cache.clear();
    _viewIds.clear();
    _callbacks = null;
  }
}
