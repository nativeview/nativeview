/// Thin Flutter [NvTableOverlay] Scene Adapter for `nv.video_player` ([VideoPlayerTable]),
/// delegating rendering and session binding to the standalone [NvVideo] widget.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';

import 'video.dart';

export 'video.dart' show NvVideo, NvVideoPlatformViewSpec, NvVideoWidgetBuilder, nvVideoResizeModeToBoxFit;

/// Immutable frame-independent snapshot of one live `nv.video_player` node.
final class NvVideoPlayerSnapshot extends NvOverlayNodeSnapshot {
  const NvVideoPlayerSnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.sessionId,
    required this.fit,
    required this.controls,
    required this.sampling,
    required this.posterUri,
    required this.initialSrc,
  });

  /// Control-plane session handle (`0` means unmanaged SSR `initial_src` bootstrap).
  final int sessionId;

  /// Single-source [NvVideoResizeMode] (`contain` = 0, `cover` = 1, `fill` = 2).
  final int fit;

  /// Whether native transport controls are enabled.
  final bool controls;

  /// Single-source `NvImageSampling` filter preference.
  final int sampling;

  /// Optional poster image URI displayed before the first decoded frame.
  final String posterUri;

  /// Unmanaged SSR bootstrap media URI (used only when [sessionId] == 0).
  final String initialSrc;

  BoxFit get boxFit => nvVideoResizeModeToBoxFit(fit);

  @override
  bool operator ==(Object other) =>
      other is NvVideoPlayerSnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.sessionId == sessionId &&
      other.fit == fit &&
      other.controls == controls &&
      other.sampling == sampling &&
      other.posterUri == posterUri &&
      other.initialSrc == initialSrc;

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
        fit,
        controls,
        sampling,
        posterUri,
        initialSrc,
      );
}

/// Interactive `nv.video_player` overlay mounted via [NvCanvasView.overlays].
///
/// Thin Scene Adapter delegating to the standalone [NvVideo] widget.
final class NvVideoPlayerTableOverlay extends NvTableOverlay<NvVideoPlayerSnapshot> {
  const NvVideoPlayerTableOverlay({
    required this.host,
    this.viewBuilder,
    this.platformOverride,
  });

  /// Surface-scoped video control-plane host managing live playback sessions and view attachments.
  final NvVideoHost host;

  /// Optional widget builder overriding the default OS PlatformView.
  final NvVideoWidgetBuilder? viewBuilder;

  /// Optional platform override for deterministic cross-platform dispatch tests.
  final TargetPlatform? platformOverride;

  @override
  Key64 get tableKey => VideoPlayerTable.key;

  @override
  NvVideoPlayerSnapshot? capture(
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
    return NvVideoPlayerSnapshot(
      nodeId: s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      sessionId: table.u32(row, VideoPlayerTable.sessionId),
      fit: normalizeVideoResizeMode(table.enumValue(row, VideoPlayerTable.fit)),
      controls: table.boolean(row, VideoPlayerTable.controls),
      sampling: table.enumValue(row, VideoPlayerTable.sampling),
      posterUri: s.str(table, row, VideoPlayerTable.posterUri),
      initialSrc: s.str(table, row, VideoPlayerTable.initialSrc),
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvVideoPlayerSnapshot snapshot,
  ) =>
      Visibility(
        visible: snapshot.visible,
        maintainState: true,
        child: NvVideo(
          host: host,
          sessionId: snapshot.sessionId,
          fit: snapshot.fit,
          controls: snapshot.controls,
          sampling: snapshot.sampling,
          posterUri: snapshot.posterUri,
          initialSrc: snapshot.initialSrc,
          disabled: snapshot.disabled,
          nodeId: snapshot.nodeId,
          viewBuilder: viewBuilder,
          platformOverride: platformOverride,
        ),
      );
}
