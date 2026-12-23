/// Standalone Flutter [NvVideo] widget backed by [NvVideoHost] and native platform views
/// (`UiKitView` on iOS, `AppKitView` on macOS, `AndroidView` on Android, `HtmlElementView` on Web,
/// or an injectable [NvVideoWidgetBuilder]).
///
/// Mount directly in any Flutter widget tree with a session handle created by `VideoClient` or
/// [NvVideoHost]—no `NvCanvasController` or `NvSceneTree` required.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';

import 'channel_backend.dart';

int _nextVideoViewToken = 1;

/// Maps a single-source [NvVideoResizeMode] value to Flutter's [BoxFit].
BoxFit nvVideoResizeModeToBoxFit(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.cover => BoxFit.cover,
      NvVideoResizeMode.fill => BoxFit.fill,
      _ => BoxFit.contain,
    };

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

/// Standalone Flutter video player widget bound to an [NvVideoHost] session or `initialSrc`.
class NvVideo extends StatefulWidget {
  const NvVideo({
    super.key,
    required this.host,
    this.sessionId = 0,
    this.fit = NvVideoResizeMode.contain,
    this.controls = true,
    this.sampling = 0,
    this.posterUri = '',
    this.initialSrc = '',
    this.disabled = false,
    this.nodeId = 0,
    this.onVideoSizeChanged,
    this.viewBuilder,
    this.platformOverride,
  });

  /// Control-plane video host managing live playback sessions and view attachments.
  final NvVideoHost host;

  /// Control-plane session handle (`0` uses unmanaged `initialSrc` bootstrap when non-empty).
  final int sessionId;

  /// Single-source [NvVideoResizeMode] (`contain` = 0, `cover` = 1, `fill` = 2).
  final int fit;

  /// Whether native transport controls are enabled.
  final bool controls;

  /// Single-source `NvImageSampling` filter preference.
  final int sampling;

  /// Optional poster image URI displayed before the first decoded frame.
  final String posterUri;

  /// Unmanaged bootstrap media URI (used only when [sessionId] == 0).
  final String initialSrc;

  /// Whether pointer input to the underlying video surface is ignored.
  final bool disabled;

  /// Optional scene node id forwarded into [NvVideoPlatformViewSpec] (`0` for standalone mounts).
  final int nodeId;

  /// Native callback invoked whenever the bound session reports new decoded video dimensions.
  final void Function(int width, int height)? onVideoSizeChanged;

  /// Optional widget builder overriding the default OS PlatformView.
  final NvVideoWidgetBuilder? viewBuilder;

  /// Optional platform override for deterministic cross-platform dispatch tests.
  final TargetPlatform? platformOverride;

  @override
  State<NvVideo> createState() => _NvVideoState();
}

class _NvVideoState extends State<NvVideo> {
  late final int _viewToken = _nextVideoViewToken++;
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
  void initState() {
    super.initState();
    _syncBinding(widget.host, widget);
  }

  @override
  void didUpdateWidget(covariant NvVideo oldWidget) {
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

  void _onVideoSizeChanged(int width, int height) {
    if (_videoWidth == width && _videoHeight == height) return;
    _videoWidth = width;
    _videoHeight = height;
    widget.onVideoSizeChanged?.call(width, height);
    if (mounted && !_syncing) {
      setState(() {});
    }
  }

  void _syncLiveProps(NvVideoHost host, NvVideo w, int normFit, String safePoster, {bool force = false}) {
    if (_boundSessionId <= 0) return;
    if (force || _fit != normFit) {
      host.updateSessionResizeMode(_boundSessionId, normFit);
      _fit = normFit;
    }
    if (force || _controls != w.controls || _posterUri != safePoster || _sampling != w.sampling) {
      host.updateSessionPresentation(
        _boundSessionId,
        controls: w.controls,
        posterUri: safePoster,
        sampling: w.sampling,
      );
      _controls = w.controls;
      _posterUri = safePoster;
      _sampling = w.sampling;
    }
  }

  void _syncBinding(NvVideoHost host, NvVideo w) {
    _syncing = true;
    try {
      final normFit = normalizeVideoResizeMode(w.fit);
      final safePoster = host.sanitizePosterUri(w.posterUri);
      if (host.isDisposed) {
        _boundSessionId = 0;
        _ownsBootstrap = false;
        _bootstrapUri = '';
        _fit = normFit;
        _controls = w.controls;
        _posterUri = safePoster;
        _sampling = w.sampling;
        _videoWidth = 0;
        _videoHeight = 0;
        return;
      }

      if (w.sessionId > 0) {
        final stillBound = !_ownsBootstrap &&
            _boundSessionId == w.sessionId &&
            host.isViewAttached(_boundSessionId, _viewToken);
        if (!stillBound) {
          _releaseBinding(host);
          if (host.attachSessionView(
            w.sessionId,
            _viewToken,
            sizeObserver: _onVideoSizeChanged,
            resizeMode: normFit,
          )) {
            final dims = host.videoDimensionsOf(w.sessionId);
            _videoWidth = dims?.width ?? 0;
            _videoHeight = dims?.height ?? 0;
            _boundSessionId = w.sessionId;
            _ownsBootstrap = false;
            _bootstrapUri = '';
            _fit = normFit;
            _syncLiveProps(host, w, normFit, safePoster, force: true);
          }
        } else {
          _syncLiveProps(host, w, normFit, safePoster);
        }
        return;
      }

      // Unmanaged SSR / standalone bootstrap path (`sessionId == 0` with validated `initialSrc`).
      String? validatedUri;
      if (w.initialSrc.isNotEmpty) {
        try {
          validatedUri = NvVideoUriPolicy.validateMediaUri(
            w.initialSrc,
            policy: host.schemePolicy,
          );
        } on DirectException {
          validatedUri = null;
        }
      }
      if (validatedUri == null) {
        _releaseBinding(host);
        _fit = normFit;
        return;
      }

      if (_ownsBootstrap && _boundSessionId > 0 && host.isViewAttached(_boundSessionId, _viewToken)) {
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
              _syncLiveProps(host, w, normFit, safePoster);
              return;
            }
          }
          if (updated) {
            _bootstrapUri = validatedUri;
            _syncLiveProps(host, w, normFit, safePoster);
            return;
          }
        } else {
          _syncLiveProps(host, w, normFit, safePoster);
          return;
        }
      }

      _releaseBinding(host);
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
        _viewToken,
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
        _syncLiveProps(host, w, normFit, safePoster, force: true);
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

  void _releaseBinding(NvVideoHost host) {
    final sid = _boundSessionId;
    final owned = _ownsBootstrap;
    _boundSessionId = 0;
    _ownsBootstrap = false;
    _bootstrapUri = '';
    _videoWidth = 0;
    _videoHeight = 0;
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
    final normFit = normalizeVideoResizeMode(widget.fit);
    final boxFit = nvVideoResizeModeToBoxFit(normFit);
    final safePoster = widget.host.sanitizePosterUri(widget.posterUri);
    final safeInitialSrc = _ownsBootstrap ? _bootstrapUri : '';
    final params = <String, Object?>{
      'nodeId': widget.nodeId,
      'sessionId': effectiveSid,
      'fit': normFit,
      'controls': widget.controls,
      'sampling': widget.sampling,
      'posterUri': safePoster,
      'initialSrc': safeInitialSrc,
    };
    final spec = NvVideoPlatformViewSpec(
      nodeId: widget.nodeId,
      sessionId: effectiveSid,
      fit: normFit,
      boxFit: boxFit,
      controls: widget.controls,
      sampling: widget.sampling,
      posterUri: safePoster,
      initialSrc: safeInitialSrc,
      videoWidth: _videoWidth,
      videoHeight: _videoHeight,
      disabled: widget.disabled,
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
    return IgnorePointer(
      ignoring: widget.disabled,
      child: ClipRect(child: SizedBox.expand(child: platformChild)),
    );
  }
}
