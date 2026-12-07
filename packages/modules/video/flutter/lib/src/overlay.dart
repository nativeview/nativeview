/// Flutter [NvTableOverlay] for `nv.video_player` ([VideoPlayerTable]): mounts real platform
/// video views (`UiKitView` on iOS, `AppKitView` on macOS, `AndroidView` on Android,
/// `HtmlElementView` on Web, or an injectable [NvVideoWidgetBuilder]), forwards `resizeMode`
/// (`contain` / `cover` / `fill`) and presentation props to the native video layer without
/// reparenting the PlatformView subtree, manages unmanaged SSR `initial_src` bootstrap with
/// automatic cleanup on dispose, and performs live session rebinding on `sessionId` changes.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';

import 'channel_backend.dart';

/// Maps a single-source [NvVideoResizeMode] value to Flutter's [BoxFit].
BoxFit nvVideoResizeModeToBoxFit(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.cover => BoxFit.cover,
      NvVideoResizeMode.fill => BoxFit.fill,
      _ => BoxFit.contain,
    };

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

  /// Single-source [NvImageSampling] filter preference.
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

/// Parameters passed to a custom [NvVideoWidgetBuilder] or native PlatformView factory.
final class NvVideoPlatformViewSpec {
  const NvVideoPlatformViewSpec({
    required this.nodeId,
    required this.sessionId,
    required this.fit,
    required this.boxFit,
    required this.controls,
    required this.sampling,
    required this.posterUri,
    required this.initialSrc,
    required this.videoWidth,
    required this.videoHeight,
    required this.disabled,
    required this.viewType,
    required this.creationParams,
  });

  final int nodeId;
  final int sessionId;
  final int fit;
  final BoxFit boxFit;
  final bool controls;
  final int sampling;
  final String posterUri;
  final String initialSrc;
  final int videoWidth;
  final int videoHeight;
  final bool disabled;
  final String viewType;
  final Map<String, Object?> creationParams;
}

/// Factory seam for custom renderers and widget tests replacing the default OS PlatformView.
typedef NvVideoWidgetBuilder = Widget Function(
  BuildContext context,
  NvVideoPlatformViewSpec spec,
);

/// Interactive `nv.video_player` overlay mounted via [NvCanvasView.overlays] (zero coupling in
/// `packages/backends/flutter`).
final class NvVideoPlayerTableOverlay extends NvTableOverlay<NvVideoPlayerSnapshot> {
  const NvVideoPlayerTableOverlay({
    required this.host,
    this.viewBuilder,
    this.platformOverride,
  });

  /// Surface-scoped video control-plane host managing live playback sessions and view attachments.
  final NvVideoHost host;

  /// Optional widget builder overriding the default OS PlatformView (`UiKitView` / `AndroidView` / `HtmlElementView`).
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
        child: IgnorePointer(
          ignoring: snapshot.disabled,
          child: _NvVideoPlayerMountWidget(
            host: host,
            snapshot: snapshot,
            viewBuilder: viewBuilder,
            platformOverride: platformOverride,
          ),
        ),
      );
}

class _NvVideoPlayerMountWidget extends StatefulWidget {
  const _NvVideoPlayerMountWidget({
    required this.host,
    required this.snapshot,
    this.viewBuilder,
    this.platformOverride,
  });

  final NvVideoHost host;
  final NvVideoPlayerSnapshot snapshot;
  final NvVideoWidgetBuilder? viewBuilder;
  final TargetPlatform? platformOverride;

  @override
  State<_NvVideoPlayerMountWidget> createState() => _NvVideoPlayerMountWidgetState();
}

class _NvVideoPlayerMountWidgetState
    extends NvHostOverlayState<_NvVideoPlayerMountWidget, NvVideoHost, NvVideoPlayerSnapshot> {
  int _boundSessionId = 0;
  bool _ownsBootstrap = false;
  String _bootstrapUri = '';
  int _fit = NvVideoResizeMode.contain;
  bool _controls = false;
  String _posterUri = '';
  int _sampling = 0;
  int _videoWidth = 0;
  int _videoHeight = 0;
  bool _syncing = false;

  @override
  NvVideoHost hostOf(_NvVideoPlayerMountWidget widget) => widget.host;

  @override
  NvVideoPlayerSnapshot snapshotOf(_NvVideoPlayerMountWidget widget) => widget.snapshot;

  void _onVideoSizeChanged(int width, int height) {
    if (_videoWidth == width && _videoHeight == height) return;
    _videoWidth = width;
    _videoHeight = height;
    if (mounted && !_syncing) {
      setState(() {});
    }
  }

  void _syncLiveProps(NvVideoHost host, NvVideoPlayerSnapshot snap, int normFit, String safePoster,
      {bool force = false}) {
    if (_boundSessionId <= 0) return;
    if (force || _fit != normFit) {
      host.updateSessionResizeMode(_boundSessionId, normFit);
      _fit = normFit;
    }
    if (force || _controls != snap.controls || _posterUri != safePoster || _sampling != snap.sampling) {
      host.updateSessionPresentation(
        _boundSessionId,
        controls: snap.controls,
        posterUri: safePoster,
        sampling: snap.sampling,
      );
      _controls = snap.controls;
      _posterUri = safePoster;
      _sampling = snap.sampling;
    }
  }

  @override
  void syncBinding(NvVideoHost host, NvVideoPlayerSnapshot snap) {
    _syncing = true;
    try {
      final normFit = normalizeVideoResizeMode(snap.fit);
      final safePoster = host.sanitizePosterUri(snap.posterUri);
      if (host.isDisposed) {
        _boundSessionId = 0;
        _ownsBootstrap = false;
        _bootstrapUri = '';
        _fit = normFit;
        _controls = snap.controls;
        _posterUri = safePoster;
        _sampling = snap.sampling;
        _videoWidth = 0;
        _videoHeight = 0;
        return;
      }

      if (snap.sessionId > 0) {
        final stillBound = !_ownsBootstrap &&
            _boundSessionId == snap.sessionId &&
            host.isViewAttached(_boundSessionId, viewToken);
        if (!stillBound) {
          releaseBinding(host);
          if (host.attachSessionView(
            snap.sessionId,
            viewToken,
            sizeObserver: _onVideoSizeChanged,
            resizeMode: normFit,
          )) {
            final dims = host.videoDimensionsOf(snap.sessionId);
            _videoWidth = dims?.width ?? 0;
            _videoHeight = dims?.height ?? 0;
            _boundSessionId = snap.sessionId;
            _ownsBootstrap = false;
            _bootstrapUri = '';
            _fit = normFit;
            _syncLiveProps(host, snap, normFit, safePoster, force: true);
          }
        } else {
          _syncLiveProps(host, snap, normFit, safePoster);
        }
        return;
      }

      // Unmanaged SSR bootstrap path (`sessionId == 0` with validated `initialSrc`).
      String? validatedUri;
      if (snap.initialSrc.isNotEmpty) {
        try {
          validatedUri = NvVideoUriPolicy.validateMediaUri(
            snap.initialSrc,
            policy: host.schemePolicy,
          );
        } on DirectException {
          validatedUri = null;
        }
      }
      if (validatedUri == null) {
        releaseBinding(host);
        _fit = normFit;
        return;
      }

      if (_ownsBootstrap && _boundSessionId > 0 && host.isViewAttached(_boundSessionId, viewToken)) {
        if (_bootstrapUri != validatedUri) {
          var updated = false;
          try {
            host.setSource(nvSurfaceToken(), _boundSessionId, validatedUri);
            updated = true;
          } on DirectException catch (e) {
            if (e.statusCode == ModStatus.notFound.code) {
              _boundSessionId = 0;
              _ownsBootstrap = false;
              _bootstrapUri = '';
            } else {
              // Preserve previous _bootstrapUri so a subsequent rebuild retries validatedUri.
              _syncLiveProps(host, snap, normFit, safePoster);
              return;
            }
          }
          if (updated) {
            _bootstrapUri = validatedUri;
            _syncLiveProps(host, snap, normFit, safePoster);
            return;
          }
        } else {
          _syncLiveProps(host, snap, normFit, safePoster);
          return;
        }
      }

      releaseBinding(host);
      final int created;
      try {
        created = host.createSession(
          nvSurfaceToken(),
          VideoPlayerConfig(
            sourceUri: validatedUri,
            autoplay: false,
            muted: false,
            looping: false,
            allowBackgroundAudio: false,
            volume: 1.0,
            playbackRate: 1.0,
            progressIntervalMs: 0,
          ),
        );
      } on DirectException {
        return;
      }
      if (host.attachSessionView(
        created,
        viewToken,
        sizeObserver: _onVideoSizeChanged,
        resizeMode: normFit,
      )) {
        final dims = host.videoDimensionsOf(created);
        _videoWidth = dims?.width ?? 0;
        _videoHeight = dims?.height ?? 0;
        _boundSessionId = created;
        _ownsBootstrap = true;
        _bootstrapUri = validatedUri;
        _fit = normFit;
        _syncLiveProps(host, snap, normFit, safePoster, force: true);
      } else {
        try {
          host.closeSession(nvSurfaceToken(), created);
        } on DirectException {
          // Already closed.
        }
      }
    } finally {
      _syncing = false;
    }
  }

  @override
  void releaseBinding(NvVideoHost host) {
    final sid = _boundSessionId;
    final owned = _ownsBootstrap;
    _boundSessionId = 0;
    _ownsBootstrap = false;
    _bootstrapUri = '';
    _videoWidth = 0;
    _videoHeight = 0;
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
    final normFit = normalizeVideoResizeMode(snap.fit);
    final boxFit = nvVideoResizeModeToBoxFit(normFit);
    final safePoster = widget.host.sanitizePosterUri(snap.posterUri);
    final safeInitialSrc = _ownsBootstrap ? _bootstrapUri : '';
    final params = <String, Object?>{
      'nodeId': snap.nodeId,
      'sessionId': effectiveSid,
      'fit': normFit,
      'controls': snap.controls,
      'sampling': snap.sampling,
      'posterUri': safePoster,
      'initialSrc': safeInitialSrc,
    };
    final spec = NvVideoPlatformViewSpec(
      nodeId: snap.nodeId,
      sessionId: effectiveSid,
      fit: normFit,
      boxFit: boxFit,
      controls: snap.controls,
      sampling: snap.sampling,
      posterUri: safePoster,
      initialSrc: safeInitialSrc,
      videoWidth: _videoWidth,
      videoHeight: _videoHeight,
      disabled: snap.disabled,
      viewType: nvVideoPlatformViewType,
      creationParams: params,
    );
    final platformChild = widget.viewBuilder?.call(context, spec) ??
        nvBuildOverlayPlatformView(
          sessionId: effectiveSid,
          viewType: spec.viewType,
          creationParams: spec.creationParams,
          platformOverride: widget.platformOverride,
        );
    return ClipRect(child: SizedBox.expand(child: platformChild));
  }
}
