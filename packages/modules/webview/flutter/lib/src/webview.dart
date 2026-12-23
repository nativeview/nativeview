/// Standalone Flutter [NvWebView] widget backed by [NvWebViewHost] and native platform views
/// (`UiKitView` on iOS, `AppKitView` on macOS, `AndroidView` on Android, `HtmlElementView` on Web,
/// or an injectable [NvWebViewWidgetBuilder]).
///
/// Mount directly in any Flutter widget tree with a session handle created by `WebViewClient` or
/// [NvWebViewHost]—no `NvCanvasController` or `NvSceneTree` required.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';

import 'channel_backend.dart';

int _nextWebViewToken = 1;

/// Parameters passed to a custom [NvWebViewWidgetBuilder] or native PlatformView factory.
final class NvWebViewPlatformViewSpec {
  const NvWebViewPlatformViewSpec({
    required this.nodeId,
    required this.sessionId,
    required this.scrollable,
    required this.disabled,
    required this.initialUrl,
    required this.viewType,
    required this.creationParams,
  });

  final int nodeId;
  final int sessionId;
  final bool scrollable;
  final bool disabled;
  final String initialUrl;
  final String viewType;
  final Map<String, Object?> creationParams;
}

/// Factory seam for custom renderers and widget tests replacing the default OS PlatformView.
typedef NvWebViewWidgetBuilder = Widget Function(
  BuildContext context,
  NvWebViewPlatformViewSpec spec,
);

/// Standalone Flutter WebView widget bound to an [NvWebViewHost] session or `initialUrl`.
class NvWebView extends StatefulWidget {
  const NvWebView({
    super.key,
    required this.host,
    this.sessionId = 0,
    this.scrollable = true,
    this.initialUrl = '',
    this.disabled = false,
    this.nodeId = 0,
    this.viewBuilder,
    this.platformOverride,
  });

  final NvWebViewHost host;
  final int sessionId;
  final bool scrollable;
  final String initialUrl;
  final bool disabled;
  final int nodeId;
  final NvWebViewWidgetBuilder? viewBuilder;
  final TargetPlatform? platformOverride;

  @override
  State<NvWebView> createState() => _NvWebViewState();
}

class _NvWebViewState extends State<NvWebView> {
  late final int _viewToken = _nextWebViewToken++;
  int _boundSessionId = 0;
  bool _ownsBootstrap = false;
  String _bootstrapUrl = '';
  bool _scrollable = true;

  @override
  void initState() {
    super.initState();
    _syncBinding(widget.host, widget);
  }

  @override
  void didUpdateWidget(covariant NvWebView oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.host, widget.host)) {
      _releaseBinding(oldWidget.host);
    }
    _syncBinding(widget.host, widget);
  }

  @override
  void dispose() {
    _releaseBinding(widget.host);
    super.dispose();
  }

  void _syncBinding(NvWebViewHost host, NvWebView w) {
    if (host.isDisposed) {
      _boundSessionId = 0;
      _ownsBootstrap = false;
      _bootstrapUrl = '';
      return;
    }

    if (w.sessionId > 0) {
      final stillBound = !_ownsBootstrap &&
          _boundSessionId == w.sessionId &&
          host.isViewAttached(_boundSessionId, _viewToken);
      if (!stillBound) {
        _releaseBinding(host);
        if (host.attachSessionView(w.sessionId, _viewToken, scrollable: w.scrollable)) {
          _boundSessionId = w.sessionId;
          _ownsBootstrap = false;
          _bootstrapUrl = '';
          _scrollable = w.scrollable;
        }
      } else if (_scrollable != w.scrollable) {
        host.setSessionScrollable(_boundSessionId, _viewToken, w.scrollable);
        _scrollable = w.scrollable;
      }
      return;
    }

    final safeUrl = NvWebviewUrlPolicy.validateUrl(w.initialUrl) ?? '';
    if (safeUrl.isEmpty) {
      _releaseBinding(host);
      _scrollable = w.scrollable;
      return;
    }

    if (_ownsBootstrap && _boundSessionId > 0 && host.isViewAttached(_boundSessionId, _viewToken)) {
      if (_bootstrapUrl != safeUrl) {
        var navigated = false;
        try {
          host.navigate(nvSurfaceToken(), _boundSessionId, safeUrl);
          navigated = true;
        } on DirectException catch (e) {
          if (e.statusCode == ModStatus.notFound.code) {
            _boundSessionId = 0;
            _ownsBootstrap = false;
            _bootstrapUrl = '';
          } else {
            if (_scrollable != w.scrollable) {
              host.setSessionScrollable(_boundSessionId, _viewToken, w.scrollable);
              _scrollable = w.scrollable;
            }
            return;
          }
        }
        if (navigated) {
          _bootstrapUrl = safeUrl;
          if (_scrollable != w.scrollable) {
            host.setSessionScrollable(_boundSessionId, _viewToken, w.scrollable);
            _scrollable = w.scrollable;
          }
          return;
        }
      } else {
        if (_scrollable != w.scrollable) {
          host.setSessionScrollable(_boundSessionId, _viewToken, w.scrollable);
          _scrollable = w.scrollable;
        }
        return;
      }
    }

    _releaseBinding(host);
    final int created;
    try {
      created = host.createSession(
        nvSurfaceToken(),
        WebViewConfig(
          initialUrl: safeUrl,
          allowsBackForward: true,
          javascriptEnabled: true,
          userAgent: null,
          dataPartition: null,
          ephemeral: false,
        ),
      );
    } on DirectException {
      return;
    }
    if (host.attachSessionView(created, _viewToken, scrollable: w.scrollable)) {
      _boundSessionId = created;
      _ownsBootstrap = true;
      _bootstrapUrl = safeUrl;
      _scrollable = w.scrollable;
    } else {
      try {
        host.closeSession(nvSurfaceToken(), created);
      } on DirectException {
        // Already closed.
      }
    }
  }

  void _releaseBinding(NvWebViewHost host) {
    final sid = _boundSessionId;
    final owned = _ownsBootstrap;
    _boundSessionId = 0;
    _ownsBootstrap = false;
    _bootstrapUrl = '';
    if (sid <= 0 || host.isDisposed) return;
    host.detachSessionView(sid, _viewToken);
    if (owned) {
      try {
        host.closeSession(nvSurfaceToken(), sid);
      } on DirectException {
        // Already torn down.
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final effectiveSid = _boundSessionId;
    final safeInitialUrl = _ownsBootstrap ? _bootstrapUrl : '';
    final params = <String, Object?>{
      'nodeId': widget.nodeId,
      'sessionId': effectiveSid,
      'scrollable': widget.scrollable,
      'initialUrl': safeInitialUrl,
    };
    final spec = NvWebViewPlatformViewSpec(
      nodeId: widget.nodeId,
      sessionId: effectiveSid,
      scrollable: widget.scrollable,
      disabled: widget.disabled,
      initialUrl: safeInitialUrl,
      viewType: nvWebViewPlatformViewType,
      creationParams: params,
    );
    final child = widget.viewBuilder?.call(context, spec) ??
        nvBuildOverlayPlatformView(
          sessionId: effectiveSid,
          viewType: spec.viewType,
          creationParams: spec.creationParams,
          platformOverride: widget.platformOverride,
        );
    return IgnorePointer(ignoring: widget.disabled, child: child);
  }
}
