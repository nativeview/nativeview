/// Standalone Flutter [StatefulWidget] (`NvLottie`) for rendering validated flat `NVLT` v2
/// `nv.res.lottie` assets (or Lottie JSON via `LottieClient`) with on-demand VSync ticks
/// (0 Hz at rest), Lottie 2.0 property slots, named markers, tint/inherited text color,
/// RTL mirroring, gradients, dashed strokes, and track mattes.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart' show Key64;
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';

import 'canvas_painter.dart';
import 'json_compiler_stub.dart' if (dart.library.ffi) 'json_compiler_ffi.dart';

/// Function that compiles standard Lottie JSON into canonical `nv.res.lottie` bytes
/// (for example `LottieClient.parseJson`).
typedef LottieJsonCompiler = Uint8List Function(String json);

int _packFlutterColorRgba(Color c) {
  final r = (c.r * 255.0).round().clamp(0, 255);
  final g = (c.g * 255.0).round().clamp(0, 255);
  final b = (c.b * 255.0).round().clamp(0, 255);
  final a = (c.a * 255.0).round().clamp(0, 255);
  return r | (g << 8) | (b << 16) | (a << 24);
}

/// Standalone Flutter widget that renders a flat `nv.res.lottie` animation directly onto
/// Flutter's [Canvas].
///
/// Uses a [SingleTickerProviderStateMixin] [Ticker] that runs **only while playback is active**
/// and stops completely (0 Hz) when paused, scrubbed (`progress >= 0`), completed in
/// [NvLottieLoopMode.once] mode, or under reduced motion.
class NvLottie extends StatefulWidget {
  /// Renders precompiled canonical `nv.res.lottie` [assetBytes].
  const NvLottie({
    super.key,
    required Uint8List this.assetBytes,
    this.playing = true,
    this.loopMode = NvLottieLoopMode.loop,
    this.fit = NvLottieFit.contain,
    this.speed = 1.0,
    this.progress = -1.0,
    this.startFrame = -1.0,
    this.endFrame = -1.0,
    this.marker,
    this.reducedMotionFrame = -1.0,
    this.playSeq = 0,
    this.reducedMotion,
    this.tint,
    this.slots,
    this.mirrorDirectional = false,
    this.inheritTextColor = false,
    this.onComplete,
    this.width,
    this.height,
    this.semanticsLabel,
  })  : json = null,
        compileJson = null;

  /// Compiles standard Lottie [json] via [compileJson] (defaulting to `LottieClient().parseJson`
  /// on native `dart:ffi` platforms) and renders the resulting `nv.res.lottie` asset.
  ///
  /// Compilation is cached in widget state and only re-runs when [json] or [compileJson] changes.
  const NvLottie.json({
    super.key,
    required String this.json,
    this.compileJson,
    this.playing = true,
    this.loopMode = NvLottieLoopMode.loop,
    this.fit = NvLottieFit.contain,
    this.speed = 1.0,
    this.progress = -1.0,
    this.startFrame = -1.0,
    this.endFrame = -1.0,
    this.marker,
    this.reducedMotionFrame = -1.0,
    this.playSeq = 0,
    this.reducedMotion,
    this.tint,
    this.slots,
    this.mirrorDirectional = false,
    this.inheritTextColor = false,
    this.onComplete,
    this.width,
    this.height,
    this.semanticsLabel,
  }) : assetBytes = null;

  /// Canonical little-endian `nv.res.lottie` asset bytes (when constructed via [NvLottie.new]).
  final Uint8List? assetBytes;

  /// Standard Lottie JSON string (when constructed via [NvLottie.json]).
  final String? json;

  /// Optional JSON compiler callback (for example `client.parseJson`).
  final LottieJsonCompiler? compileJson;

  /// Whether playback is running when not scrubbed or in reduced motion.
  final bool playing;

  /// Playback loop mode ([NvLottieLoopMode.once], [NvLottieLoopMode.loop],
  /// [NvLottieLoopMode.pingPong]).
  final int loopMode;

  /// Composition fit mode ([NvLottieFit.contain], [NvLottieFit.cover], [NvLottieFit.fill]).
  final int fit;

  /// Playback speed multiplier (clamped to `[-16.0, 16.0]`; negative plays in reverse).
  final double speed;

  /// Normalized scrub position in `[0.0, 1.0]`; negative values disable scrubbing.
  final double progress;

  /// Optional segment start frame; negative values use the composition's `inFrame` (or [marker]).
  final double startFrame;

  /// Optional segment end frame; negative values use the composition's `outFrame` (or [marker]).
  final double endFrame;

  /// Optional named marker (`cm`) selecting `[marker.time, marker.endFrame]` when [startFrame]
  /// and [endFrame] are both negative.
  final String? marker;

  /// Poster frame displayed under reduced motion; negative values use the segment start frame.
  final double reducedMotionFrame;

  /// Monotonic sequence number; incrementing restarts playback from the segment start.
  final int playSeq;

  /// Optional reduced-motion override; defaults to `MediaQuery.maybeDisableAnimationsOf(context)`.
  final bool? reducedMotion;

  /// Optional convenience tint overriding the `"color.primary"` property slot.
  final Color? tint;

  /// Optional validated `NVLS` v1 Lottie 2.0 property slot overrides.
  final LottieSlotOverridesView? slots;

  /// Mirrors composition geometry horizontally when ambient [Directionality] is [TextDirection.rtl].
  final bool mirrorDirectional;

  /// Binds `"color.primary"` to ambient [DefaultTextStyle] color when [tint] is unset and
  /// `"color.primary"` is not explicitly overridden in [slots].
  final bool inheritTextColor;

  /// Invoked when [NvLottieLoopMode.once] playback reaches its end frame.
  final VoidCallback? onComplete;

  /// Optional explicit logical width.
  final double? width;

  /// Optional explicit logical height.
  final double? height;

  /// Optional accessibility label describing this animation.
  final String? semanticsLabel;

  @override
  State<NvLottie> createState() => NvLottieState();
}

final class _LottieRepaintSignal extends ChangeNotifier {
  void bump() => notifyListeners();
}

/// State for [NvLottie], managing decoded asset caching, playback stepping, and 0 Hz idle ticking.
class NvLottieState extends State<NvLottie> with SingleTickerProviderStateMixin {
  final LottiePlayback _playback = LottiePlayback();
  final LottieEvaluator _evaluator = LottieEvaluator();
  final LottieCanvasPainter _canvasPainter = LottieCanvasPainter();
  final _LottieRepaintSignal _repaint = _LottieRepaintSignal();

  late final Ticker _ticker;
  LottieAsset? _asset;
  Duration? _lastElapsed;
  bool _mediaQueryReducedMotion = false;
  bool _ambientRtl = false;
  Color? _ambientTextColor;
  bool _dependenciesInitialized = false;

  @visibleForTesting
  bool get isTickerActive => _ticker.isActive;

  @visibleForTesting
  bool get isPlaybackActive => _playback.active;

  @visibleForTesting
  double get currentFrame => _playback.frame;

  @visibleForTesting
  LottieAsset? get decodedAsset => _asset;

  /// Looks up a named marker (`cm`) in the currently decoded asset in O(log M).
  LottieMarker? findMarker(String name) => _asset?.marker(name);

  /// Looks up a named marker by [Key64] in the currently decoded asset in O(log M).
  LottieMarker? findMarkerByKey(Key64 key) => _asset?.markerByKey(key);

  bool get _effectiveReducedMotion => widget.reducedMotion ?? _mediaQueryReducedMotion;

  int? get _effectivePrimaryColor {
    if (widget.tint != null) return _packFlutterColorRgba(widget.tint!);
    if (widget.inheritTextColor) {
      final tc = _ambientTextColor;
      return tc != null ? _packFlutterColorRgba(tc) : 0xFF000000;
    }
    return null;
  }

  LottieProps _buildProps() {
    final safeSpeed = widget.speed.isFinite ? widget.speed.clamp(-16.0, 16.0) : 1.0;
    final safeProgress = widget.progress.isFinite ? widget.progress : -1.0;
    var safeStart = widget.startFrame.isFinite ? widget.startFrame : -1.0;
    var safeEnd = widget.endFrame.isFinite ? widget.endFrame : -1.0;
    final markerName = widget.marker;
    if (markerName != null && _asset != null && safeStart < 0.0 && safeEnd < 0.0) {
      final m = _asset!.marker(markerName);
      if (m != null) {
        safeStart = m.time;
        safeEnd = m.endFrame;
      }
    }
    final safeRm = widget.reducedMotionFrame.isFinite ? widget.reducedMotionFrame : -1.0;
    final flags = (widget.reducedMotion == true ? NvLottiePolicy.lottieFlagReducedMotion : 0) |
        (widget.mirrorDirectional ? NvLottiePolicy.lottieFlagMirrorDirectional : 0) |
        (widget.inheritTextColor ? NvLottiePolicy.lottieFlagInheritTextColor : 0);
    return LottieProps(
      playing: widget.playing,
      loopMode: widget.loopMode,
      fit: widget.fit,
      flags: flags,
      speed: safeSpeed,
      progress: safeProgress,
      startFrame: safeStart,
      endFrame: safeEnd,
      reducedMotionFrame: safeRm,
      playSeq: widget.playSeq,
      tint: widget.tint != null ? _packFlutterColorRgba(widget.tint!) : null,
      slotsWords: widget.slots?.words,
      mirrorDirectional: widget.mirrorDirectional,
      inheritTextColor: widget.inheritTextColor,
    );
  }

  void _reloadAsset() {
    final Uint8List? bytes;
    if (widget.assetBytes != null) {
      bytes = widget.assetBytes;
    } else if (widget.json != null) {
      final compiler = widget.compileJson ?? compileLottieJsonDefault;
      bytes = compiler(widget.json!);
    } else {
      bytes = null;
    }
    _asset = bytes != null ? LottieAsset.tryDecode(bytes) : null;
  }

  void _startTicker() {
    if (!_ticker.isActive) {
      _lastElapsed = null;
      _ticker.start();
    }
  }

  void _stopTicker() {
    if (_ticker.isActive) {
      _ticker.stop();
    }
    _lastElapsed = null;
  }

  void _syncPlayback({required double dtSec, required bool notifyPaint}) {
    final asset = _asset;
    if (asset == null) {
      _playback.active = false;
      _stopTicker();
      if (notifyPaint) {
        _repaint.bump();
      }
      return;
    }

    final props = _buildProps();
    _playback.step(
      props,
      asset.header,
      dtSec,
      forceReducedMotion: _effectiveReducedMotion,
    );
    _evaluator.evaluateFrame(
      asset.words,
      asset.header,
      _playback.frame,
      slots: widget.slots,
      primaryColor: _effectivePrimaryColor,
      mirrorX: widget.mirrorDirectional && _ambientRtl,
    );

    if (_playback.active) {
      _startTicker();
    } else {
      _stopTicker();
    }

    if (notifyPaint) {
      _repaint.bump();
    }

    if (_playback.justCompleted) {
      widget.onComplete?.call();
    }
  }

  void _onTick(Duration elapsed) {
    final dtSec = _lastElapsed == null
        ? 0.0
        : math.max(0.0, (elapsed - _lastElapsed!).inMicroseconds * 1e-6);
    _lastElapsed = elapsed;
    _syncPlayback(dtSec: dtSec, notifyPaint: true);
  }

  @override
  void initState() {
    super.initState();
    _ticker = createTicker(_onTick);
    _reloadAsset();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final disableAnimations = MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    final isRtl = Directionality.maybeOf(context) == TextDirection.rtl;
    final textColor = DefaultTextStyle.of(context).style.color;
    if (!_dependenciesInitialized ||
        disableAnimations != _mediaQueryReducedMotion ||
        isRtl != _ambientRtl ||
        textColor != _ambientTextColor) {
      _dependenciesInitialized = true;
      _mediaQueryReducedMotion = disableAnimations;
      _ambientRtl = isRtl;
      _ambientTextColor = textColor;
      _syncPlayback(dtSec: 0.0, notifyPaint: true);
    }
  }

  @override
  void didUpdateWidget(covariant NvLottie oldWidget) {
    super.didUpdateWidget(oldWidget);
    final sourceChanged = !identical(oldWidget.assetBytes, widget.assetBytes) ||
        oldWidget.json != widget.json ||
        oldWidget.compileJson != widget.compileJson;
    if (sourceChanged) {
      _reloadAsset();
    }
    _syncPlayback(dtSec: 0.0, notifyPaint: true);
  }

  @override
  void dispose() {
    _ticker.dispose();
    _repaint.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final asset = _asset;
    final defaultSize = Size(
      widget.width ?? asset?.width ?? 0.0,
      widget.height ?? asset?.height ?? 0.0,
    );

    Widget child = RepaintBoundary(
      child: CustomPaint(
        size: defaultSize,
        painter: _NvLottieCustomPainter(
          canvasPainter: _canvasPainter,
          asset: asset,
          evaluator: _evaluator,
          fit: widget.fit,
          repaint: _repaint,
        ),
      ),
    );

    if (widget.width != null || widget.height != null) {
      child = SizedBox(
        width: widget.width,
        height: widget.height,
        child: child,
      );
    }

    final label = widget.semanticsLabel;
    if (label != null) {
      child = Semantics(
        label: label,
        image: true,
        excludeSemantics: true,
        child: child,
      );
    }

    return child;
  }
}

final class _NvLottieCustomPainter extends CustomPainter {
  _NvLottieCustomPainter({
    required this.canvasPainter,
    required this.asset,
    required this.evaluator,
    required this.fit,
    required Listenable repaint,
  }) : super(repaint: repaint);

  final LottieCanvasPainter canvasPainter;
  final LottieAsset? asset;
  final LottieEvaluator evaluator;
  final int fit;

  @override
  void paint(Canvas canvas, Size size) {
    final currentAsset = asset;
    if (currentAsset == null || size.isEmpty) return;
    canvasPainter.paintFitted(
      canvas,
      Offset.zero & size,
      currentAsset.header,
      evaluator,
      fit: fit,
    );
  }

  @override
  bool shouldRepaint(covariant _NvLottieCustomPainter oldDelegate) =>
      !identical(oldDelegate.asset, asset) || oldDelegate.fit != fit;
}
