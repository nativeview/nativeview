/// Standalone Flutter [NvVideo] widget backed by [NvVideoHost] and native platform views
/// (`UiKitView` on iOS, `AppKitView` on macOS, `AndroidView` on Android, `HtmlElementView` on Web,
/// or an injectable [NvVideoWidgetBuilder]).
///
/// Mount directly in any Flutter widget tree with a session handle created by `VideoClient` or
/// [NvVideoHost]—no `NvCanvasController` or `NvSceneTree` required.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart'
    show NvFraming, NvImageFit, NvObjectPosition, NvViewBox;
import 'package:nativeview_video_dart/nativeview_video_dart.dart';

import 'channel_backend.dart';

int _nextVideoViewToken = 1;

/// Maps a single-source [NvVideoResizeMode] value to Flutter's [BoxFit].
BoxFit nvVideoResizeModeToBoxFit(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.cover => BoxFit.cover,
      NvVideoResizeMode.fill => BoxFit.fill,
      NvVideoResizeMode.none => BoxFit.none,
      NvVideoResizeMode.scaleDown => BoxFit.scaleDown,
      _ => BoxFit.contain,
    };

/// Maps [NvVideoResizeMode] to `nativeview_media_fit_dart`'s [NvImageFit].
int nvVideoResizeModeToImageFit(int fitMode) => switch (fitMode) {
      NvVideoResizeMode.cover => NvImageFit.cover,
      NvVideoResizeMode.fill => NvImageFit.fill,
      NvVideoResizeMode.none => NvImageFit.none,
      NvVideoResizeMode.scaleDown => NvImageFit.scaleDown,
      _ => NvImageFit.contain,
    };

/// Parameters passed to a custom [NvVideoWidgetBuilder] or native PlatformView factory.
final class NvVideoPlatformViewSpec {
  const NvVideoPlatformViewSpec({
    required this.nodeId,
    required this.sessionId,
    required this.fit,
    required this.boxFit,
    required this.framing,
    required this.controls,
    required this.pip,
    this.pipRequestGen = 0,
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
  final NvFraming framing;
  final bool controls;
  final bool pip;
  final int pipRequestGen;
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
    this.positionX = 0.5,
    this.positionY = 0.5,
    this.viewX = 0.0,
    this.viewY = 0.0,
    this.viewW = 1.0,
    this.viewH = 1.0,
    this.controls = true,
    this.pip = false,
    this.pipRequestGen = 0,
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

  /// Single-source [NvVideoResizeMode] (`contain`=0, `cover`=1, `fill`=2, `none`=3, `scaleDown`=4).
  final int fit;

  /// Horizontal alignment fraction (`0.0`..`1.0`, CSS `object-position`).
  final double positionX;

  /// Vertical alignment fraction (`0.0`..`1.0`, CSS `object-position`).
  final double positionY;

  /// Crop view-box origin X/Y and extent W/H fractions (CSS `object-view-box`).
  final double viewX;
  final double viewY;
  final double viewW;
  final double viewH;

  /// Whether native transport controls are enabled.
  final bool controls;

  /// Whether Picture-in-Picture presentation is requested.
  final bool pip;

  /// Authoritative Picture-in-Picture request generation (`0` = none).
  final int pipRequestGen;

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

class _NvVideoState extends NvHostOverlayState<NvVideo, NvVideoHost, NvVideo> {
  late final int _viewToken = _nextVideoViewToken++;
  int _boundSessionId = 0;
  bool _ownsBootstrap = false;
  String _bootstrapUri = '';
  int _fit = NvVideoResizeMode.contain;
  double _positionX = 0.5;
  double _positionY = 0.5;
  double _viewX = 0.0;
  double _viewY = 0.0;
  double _viewW = 1.0;
  double _viewH = 1.0;
  bool _controls = false;
  bool _pip = false;
  int _pipRequestGen = 0;
  String _posterUri = '';
  int _sampling = 0;
  int _videoWidth = 0;
  int _videoHeight = 0;
  bool _syncing = false;

  @override
  NvVideoHost hostOf(NvVideo w) => w.host;

  @override
  NvVideo snapshotOf(NvVideo w) => w;

  @override
  void syncBinding(NvVideoHost host, NvVideo w) => _syncBinding(host, w);

  @override
  void releaseBinding(NvVideoHost host) => _releaseBinding(host);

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
    final presentationChanged = force ||
        _controls != w.controls ||
        _posterUri != safePoster ||
        _sampling != w.sampling ||
        _positionX != w.positionX ||
        _positionY != w.positionY ||
        _viewX != w.viewX ||
        _viewY != w.viewY ||
        _viewW != w.viewW ||
        _viewH != w.viewH ||
        _pip != w.pip ||
        _pipRequestGen != w.pipRequestGen;
    if (presentationChanged) {
      host.updateSessionPresentation(
        _boundSessionId,
        controls: w.controls,
        posterUri: safePoster,
        sampling: w.sampling,
        positionX: w.positionX,
        positionY: w.positionY,
        viewX: w.viewX,
        viewY: w.viewY,
        viewW: w.viewW,
        viewH: w.viewH,
        pip: w.pip,
        pipRequestGen: w.pipRequestGen,
      );
      _controls = w.controls;
      _posterUri = safePoster;
      _sampling = w.sampling;
      _positionX = w.positionX;
      _positionY = w.positionY;
      _viewX = w.viewX;
      _viewY = w.viewY;
      _viewW = w.viewW;
      _viewH = w.viewH;
      _pip = w.pip;
      _pipRequestGen = w.pipRequestGen;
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
    final framing = NvFraming(
      nvVideoResizeModeToImageFit(normFit),
      position: NvObjectPosition(widget.positionX, widget.positionY),
      viewBox: NvViewBox(widget.viewX, widget.viewY, widget.viewW, widget.viewH),
    );
    final safePoster = widget.host.sanitizePosterUri(widget.posterUri);
    final safeInitialSrc = _ownsBootstrap ? _bootstrapUri : '';
    final params = <String, Object?>{
      'nodeId': widget.nodeId,
      'sessionId': effectiveSid,
      'fit': normFit,
      'positionX': widget.positionX,
      'positionY': widget.positionY,
      'viewX': widget.viewX,
      'viewY': widget.viewY,
      'viewW': widget.viewW,
      'viewH': widget.viewH,
      'controls': widget.controls,
      'pip': widget.pip,
      'pipRequestGen': widget.pipRequestGen,
      'sampling': widget.sampling,
      'posterUri': safePoster,
      'initialSrc': safeInitialSrc,
    };
    final spec = NvVideoPlatformViewSpec(
      nodeId: widget.nodeId,
      sessionId: effectiveSid,
      fit: normFit,
      boxFit: boxFit,
      framing: framing,
      controls: widget.controls,
      pip: widget.pip,
      pipRequestGen: widget.pipRequestGen,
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
