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
    this.positionX = 0.5,
    this.positionY = 0.5,
    this.viewX = 0.0,
    this.viewY = 0.0,
    this.viewW = 1.0,
    this.viewH = 1.0,
    required this.controls,
    this.pip = false,
    this.pipRequestGen = 0,
    required this.sampling,
    required this.posterUri,
    required this.initialSrc,
  });

  /// Control-plane session handle (`0` means unmanaged SSR `initial_src` bootstrap).
  final int sessionId;

  /// Single-source [NvVideoResizeMode] (`contain`=0, `cover`=1, `fill`=2, `none`=3, `scaleDown`=4).
  final int fit;

  final double positionX;
  final double positionY;
  final double viewX;
  final double viewY;
  final double viewW;
  final double viewH;

  /// Whether native transport controls are enabled.
  final bool controls;

  /// Whether Picture-in-Picture presentation is requested.
  final bool pip;

  /// Authoritative Picture-in-Picture request generation.
  final int pipRequestGen;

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
      other.positionX == positionX &&
      other.positionY == positionY &&
      other.viewX == viewX &&
      other.viewY == viewY &&
      other.viewW == viewW &&
      other.viewH == viewH &&
      other.controls == controls &&
      other.pip == pip &&
      other.pipRequestGen == pipRequestGen &&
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
        Object.hash(positionX, positionY, viewX, viewY, viewW, viewH),
        controls,
        pip,
        pipRequestGen,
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
      positionX: table.f32(row, VideoPlayerTable.positionX),
      positionY: table.f32(row, VideoPlayerTable.positionY),
      viewX: table.f32(row, VideoPlayerTable.viewX),
      viewY: table.f32(row, VideoPlayerTable.viewY),
      viewW: table.f32(row, VideoPlayerTable.viewW),
      viewH: table.f32(row, VideoPlayerTable.viewH),
      controls: table.boolean(row, VideoPlayerTable.controls),
      pip: table.boolean(row, VideoPlayerTable.pip),
      pipRequestGen: table.u32(row, VideoPlayerTable.pipRequestGen),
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
          positionX: snapshot.positionX,
          positionY: snapshot.positionY,
          viewX: snapshot.viewX,
          viewY: snapshot.viewY,
          viewW: snapshot.viewW,
          viewH: snapshot.viewH,
          controls: snapshot.controls,
          pip: snapshot.pip,
          pipRequestGen: snapshot.pipRequestGen,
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
