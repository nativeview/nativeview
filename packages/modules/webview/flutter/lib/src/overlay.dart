/// Thin Flutter [NvTableOverlay] Scene Adapter for `nv.web_view` ([WebViewTable]),
/// delegating rendering and session binding to the standalone [NvWebView] widget.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';

import 'webview.dart';

export 'webview.dart' show NvWebView, NvWebViewPlatformViewSpec, NvWebViewWidgetBuilder;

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

/// Interactive `nv.web_view` overlay mounted via [NvCanvasView.overlays].
///
/// Thin Scene Adapter delegating to the standalone [NvWebView] widget.
final class NvWebViewTableOverlay extends NvTableOverlay<NvWebViewSnapshot> {
  const NvWebViewTableOverlay({
    required this.host,
    this.viewBuilder,
    this.platformOverride,
  });

  final NvWebViewHost host;
  final NvWebViewWidgetBuilder? viewBuilder;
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
        child: NvWebView(
          host: host,
          sessionId: snapshot.sessionId,
          scrollable: snapshot.scrollable,
          initialUrl: snapshot.initialUrl,
          disabled: snapshot.disabled,
          nodeId: snapshot.nodeId,
          viewBuilder: viewBuilder,
          platformOverride: platformOverride,
        ),
      );
}
