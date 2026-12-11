/// Flutter [NvTableOverlay] for `nv.web_view` ([WebViewTable]): mounts real platform WebViews
/// (`UiKitView` on iOS, `AppKitView` on macOS, `AndroidView` on Android, `HtmlElementView` on Web,
/// or an injectable [NvWebViewWidgetBuilder]), manages unmanaged SSR `initial_url` bootstrap with
/// automatic cleanup on dispose, and performs live session rebinding on `sessionId` changes.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';

import 'channel_backend.dart';

/// Immutable frame-independent snapshot of one live `nv.web_view` node.
final class NvWebViewSnapshot extends NvOverlayNodeSnapshot {
  const NvWebViewSnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.sessionId,
    required this.scrollable,
    required this.initialUrl,
  });

  /// Control-plane session handle (`0` means unmanaged SSR `initial_url` bootstrap).
  final int sessionId;

  /// Whether scrolling is enabled on the hosted WebView.
  final bool scrollable;

  /// Unmanaged SSR bootstrap URL (used only when [sessionId] == 0).
  final String initialUrl;

  @override
  bool operator ==(Object other) =>
      other is NvWebViewSnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.sessionId == sessionId &&
      other.scrollable == scrollable &&
      other.initialUrl == initialUrl;

  @override
  int get hashCode => Object.hash(
        nodeId,
        rect,
        textStyle,
        visible,
        disabled,
        zOrder,
        clipRect,
        transform,
        sessionId,
        scrollable,
        initialUrl,
      );
}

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

/// Interactive `nv.web_view` overlay mounted via [NvCanvasView.overlays] (zero coupling in
/// `packages/backends/flutter`).
final class NvWebViewTableOverlay extends NvTableOverlay<NvWebViewSnapshot> {
  const NvWebViewTableOverlay({
    required this.host,
    this.viewBuilder,
    this.platformOverride,
  });

  /// Surface-scoped WebView control-plane host managing live sessions and view attachment.
  final NvWebViewHost host;

  /// Optional widget builder overriding the default OS PlatformView (`UiKitView` / `AndroidView` / `HtmlElementView`).
  final NvWebViewWidgetBuilder? viewBuilder;

  /// Optional platform override for deterministic cross-platform dispatch tests.
  final TargetPlatform? platformOverride;

  @override
  Key64 get tableKey => WebViewTable.key;

  @override
  NvWebViewSnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) {
    final s = tree.s;
    return NvWebViewSnapshot(
      nodeId: s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      sessionId: table.u32(row, WebViewTable.sessionId),
      scrollable: table.boolean(row, WebViewTable.scrollable),
      initialUrl: s.str(table, row, WebViewTable.initialUrl),
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvWebViewSnapshot snapshot,
  ) =>
      Visibility(
        visible: snapshot.visible,
        maintainState: true,
        child: IgnorePointer(
          ignoring: snapshot.disabled,
          child: _NvWebViewMountWidget(
            host: host,
            snapshot: snapshot,
            viewBuilder: viewBuilder,
            platformOverride: platformOverride,
          ),
        ),
      );
}

class _NvWebViewMountWidget extends StatefulWidget {
  const _NvWebViewMountWidget({
    required this.host,
    required this.snapshot,
    this.viewBuilder,
    this.platformOverride,
  });

  final NvWebViewHost host;
  final NvWebViewSnapshot snapshot;
  final NvWebViewWidgetBuilder? viewBuilder;
  final TargetPlatform? platformOverride;

  @override
  State<_NvWebViewMountWidget> createState() => _NvWebViewMountWidgetState();
}

class _NvWebViewMountWidgetState
    extends NvHostOverlayState<_NvWebViewMountWidget, NvWebViewHost, NvWebViewSnapshot> {
  int _boundSessionId = 0;
  bool _ownsBootstrap = false;
  String _bootstrapUrl = '';
  bool _scrollable = true;

  @override
  NvWebViewHost hostOf(_NvWebViewMountWidget widget) => widget.host;

  @override
  NvWebViewSnapshot snapshotOf(_NvWebViewMountWidget widget) => widget.snapshot;

  @override
  void syncBinding(NvWebViewHost host, NvWebViewSnapshot snap) {
    if (host.isDisposed) {
      _boundSessionId = 0;
      _ownsBootstrap = false;
      _bootstrapUrl = '';
      return;
    }

    if (snap.sessionId > 0) {
      final stillBound = !_ownsBootstrap &&
          _boundSessionId == snap.sessionId &&
          host.isViewAttached(_boundSessionId, viewToken);
      if (!stillBound) {
        releaseBinding(host);
        if (host.attachSessionView(snap.sessionId, viewToken, scrollable: snap.scrollable)) {
          _boundSessionId = snap.sessionId;
          _ownsBootstrap = false;
          _bootstrapUrl = '';
          _scrollable = snap.scrollable;
        }
      } else if (_scrollable != snap.scrollable) {
        host.setSessionScrollable(_boundSessionId, viewToken, snap.scrollable);
        _scrollable = snap.scrollable;
      }
      return;
    }

    // Unmanaged SSR bootstrap path (`sessionId == 0` with validated `initialUrl`).
    final safeUrl = NvWebviewUrlPolicy.validateUrl(snap.initialUrl) ?? '';
    if (safeUrl.isEmpty) {
      releaseBinding(host);
      _scrollable = snap.scrollable;
      return;
    }

    if (_ownsBootstrap && _boundSessionId > 0 && host.isViewAttached(_boundSessionId, viewToken)) {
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
            // Preserve previous _bootstrapUrl so a subsequent update retries safeUrl.
            if (_scrollable != snap.scrollable) {
              host.setSessionScrollable(_boundSessionId, viewToken, snap.scrollable);
              _scrollable = snap.scrollable;
            }
            return;
          }
        }
        if (navigated) {
          _bootstrapUrl = safeUrl;
          if (_scrollable != snap.scrollable) {
            host.setSessionScrollable(_boundSessionId, viewToken, snap.scrollable);
            _scrollable = snap.scrollable;
          }
          return;
        }
      } else {
        if (_scrollable != snap.scrollable) {
          host.setSessionScrollable(_boundSessionId, viewToken, snap.scrollable);
          _scrollable = snap.scrollable;
        }
        return;
      }
    }

    releaseBinding(host);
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
    if (host.attachSessionView(created, viewToken, scrollable: snap.scrollable)) {
      _boundSessionId = created;
      _ownsBootstrap = true;
      _bootstrapUrl = safeUrl;
      _scrollable = snap.scrollable;
    } else {
      try {
        host.closeSession(nvSurfaceToken(), created);
      } on DirectException {
        // Already closed.
      }
    }
  }

  @override
  void releaseBinding(NvWebViewHost host) {
    final sid = _boundSessionId;
    final owned = _ownsBootstrap;
    _boundSessionId = 0;
    _ownsBootstrap = false;
    _bootstrapUrl = '';
    if (sid <= 0 || host.isDisposed) return;
    host.detachSessionView(sid, viewToken);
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
    final snap = widget.snapshot;
    final effectiveSid = _boundSessionId;
    final safeInitialUrl = _ownsBootstrap ? _bootstrapUrl : '';
    final params = <String, Object?>{
      'nodeId': snap.nodeId,
      'sessionId': effectiveSid,
      'scrollable': snap.scrollable,
      'initialUrl': safeInitialUrl,
    };
    final spec = NvWebViewPlatformViewSpec(
      nodeId: snap.nodeId,
      sessionId: effectiveSid,
      scrollable: snap.scrollable,
      disabled: snap.disabled,
      initialUrl: safeInitialUrl,
      viewType: nvWebViewPlatformViewType,
      creationParams: params,
    );
    if (widget.viewBuilder case final custom?) {
      return custom(context, spec);
    }
    return nvBuildOverlayPlatformView(
      sessionId: effectiveSid,
      viewType: spec.viewType,
      creationParams: spec.creationParams,
      platformOverride: widget.platformOverride,
    );
  }
}
