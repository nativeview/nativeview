/// Flutter [NvTableOverlay] for `nv.web_view` ([WebViewTable]): mounts real platform WebViews
/// (`UiKitView` on iOS/macOS, `AndroidView` on Android, `HtmlElementView` on Web, or an injectable
/// [NvWebViewWidgetBuilder]), manages unmanaged SSR `initial_url` bootstrap with automatic cleanup
/// on dispose, and performs live session rebinding on `sessionId` changes.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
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

class _NvWebViewMountWidgetState extends State<_NvWebViewMountWidget> {
  final Object _viewToken = Object();
  int _boundSessionId = 0;
  bool _ownsBootstrap = false;
  String _bootstrapUrl = '';
  bool _scrollable = true;

  @override
  void initState() {
    super.initState();
    _syncBinding(widget.host, widget.snapshot);
  }

  @override
  void didUpdateWidget(covariant _NvWebViewMountWidget oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.host, widget.host)) {
      _releaseBinding(oldWidget.host);
    }
    _syncBinding(widget.host, widget.snapshot);
  }

  @override
  void dispose() {
    _releaseBinding(widget.host);
    super.dispose();
  }

  void _syncBinding(NvWebViewHost host, NvWebViewSnapshot snap) {
    if (host.isDisposed) {
      _boundSessionId = 0;
      _ownsBootstrap = false;
      _bootstrapUrl = '';
      return;
    }

    if (snap.sessionId > 0) {
      if (_ownsBootstrap || _boundSessionId != snap.sessionId) {
        _releaseBinding(host);
        if (host.attachSessionView(snap.sessionId, _viewToken, scrollable: snap.scrollable)) {
          _boundSessionId = snap.sessionId;
          _ownsBootstrap = false;
          _bootstrapUrl = '';
          _scrollable = snap.scrollable;
        }
      } else if (_scrollable != snap.scrollable) {
        host.setSessionScrollable(_boundSessionId, _viewToken, snap.scrollable);
        _scrollable = snap.scrollable;
      }
      return;
    }

    // Unmanaged SSR bootstrap path (`sessionId == 0` with validated `initialUrl`).
    final safeUrl = NvWebviewUrlPolicy.validateUrl(snap.initialUrl) ?? '';
    if (safeUrl.isEmpty) {
      _releaseBinding(host);
      _scrollable = snap.scrollable;
      return;
    }

    if (_ownsBootstrap && _boundSessionId > 0) {
      if (_bootstrapUrl != safeUrl) {
        var navigated = true;
        try {
          host.navigate(nvSurfaceToken(), _boundSessionId, safeUrl);
        } on DirectException catch (e) {
          if (e.statusCode == ModStatus.notFound.code) {
            _boundSessionId = 0;
            _ownsBootstrap = false;
            _bootstrapUrl = '';
            navigated = false;
          }
        }
        if (navigated) {
          _bootstrapUrl = safeUrl;
          if (_scrollable != snap.scrollable) {
            host.setSessionScrollable(_boundSessionId, _viewToken, snap.scrollable);
            _scrollable = snap.scrollable;
          }
          return;
        }
      } else {
        if (_scrollable != snap.scrollable) {
          host.setSessionScrollable(_boundSessionId, _viewToken, snap.scrollable);
          _scrollable = snap.scrollable;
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
        ),
      );
    } on DirectException {
      return;
    }
    if (host.attachSessionView(created, _viewToken, scrollable: snap.scrollable)) {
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
    final snap = widget.snapshot;
    final effectiveSid = _boundSessionId;
    final params = <String, Object?>{
      'nodeId': snap.nodeId,
      'sessionId': effectiveSid,
      'scrollable': snap.scrollable,
      'initialUrl': snap.initialUrl,
    };
    final spec = NvWebViewPlatformViewSpec(
      nodeId: snap.nodeId,
      sessionId: effectiveSid,
      scrollable: snap.scrollable,
      disabled: snap.disabled,
      initialUrl: snap.initialUrl,
      viewType: nvWebViewPlatformViewType,
      creationParams: params,
    );
    if (widget.viewBuilder case final custom?) {
      return custom(context, spec);
    }
    if (kIsWeb) {
      return HtmlElementView(
        key: ValueKey<int>(effectiveSid),
        viewType: spec.viewType,
        creationParams: spec.creationParams,
      );
    }
    final platform = widget.platformOverride ?? defaultTargetPlatform;
    return switch (platform) {
      TargetPlatform.iOS || TargetPlatform.macOS => UiKitView(
          key: ValueKey<int>(effectiveSid),
          viewType: spec.viewType,
          creationParams: spec.creationParams,
          creationParamsCodec: const StandardMessageCodec(),
        ),
      TargetPlatform.android => AndroidView(
          key: ValueKey<int>(effectiveSid),
          viewType: spec.viewType,
          creationParams: spec.creationParams,
          creationParamsCodec: const StandardMessageCodec(),
        ),
      _ => SizedBox.expand(key: ValueKey<int>(effectiveSid)),
    };
  }
}
