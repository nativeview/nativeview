/// Flutter splash overlay widget (`NvSplashOverlay`) driving background, centered artwork,
/// live `RenderBox` geometry reporting, `Instant` / `Fade` / `ScaleFade` exit transitions,
/// and `MediaQuery.disableAnimations` reduced-motion support.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_splash_dart/web.dart';

import 'adapter.dart';

/// Renders a full-bleed splash screen overlay above [child], synchronized with [adapter].
///
/// Measures the live viewport and centered icon [RenderBox] geometry for `adapter.metrics()`,
/// animates `Fade` and `ScaleFade` via [AnimationController] with `Curves.easeOutCubic`, and
/// collapses animated transitions to an instant dismissal when `MediaQuery.disableAnimations`
/// is enabled.
class NvSplashOverlay extends StatefulWidget {
  NvSplashOverlay({
    super.key,
    required this.adapter,
    required this.child,
    this.backgroundColor = const Color(0xFFFFFFFF),
    this.darkBackgroundColor,
    this.image,
    this.darkImage,
    double? imageWidth,
    this.holdManual = false,
    this.reducedMotionOverride,
  }) : imageWidth = imageWidth ?? NvSplashPolicy.defaultImageWidthDp.toDouble() {
    if (!this.imageWidth.isFinite ||
        this.imageWidth < NvSplashPolicy.minImageWidthDp ||
        this.imageWidth > NvSplashPolicy.maxImageWidthDp) {
      throw ArgumentError.value(
        this.imageWidth,
        'imageWidth',
        'must be within ${NvSplashPolicy.minImageWidthDp}..=${NvSplashPolicy.maxImageWidthDp}',
      );
    }
  }

  /// Adapter wired into `DartSplashHost` / `NvDirectOsModules`.
  final FlutterSplashAdapter adapter;

  /// Application content rendered beneath the splash layer.
  final Widget child;

  /// Light/default splash background color.
  final Color backgroundColor;

  /// Optional dark-mode splash background color (defaults to [backgroundColor]).
  final Color? darkBackgroundColor;

  /// Optional light/default centered splash artwork widget.
  final Widget? image;

  /// Optional dark-mode centered splash artwork widget.
  final Widget? darkImage;

  /// Logical width of the centered splash artwork in dp (`NvSplashPolicy.minImageWidthDp..=max`).
  final double imageWidth;

  /// When `true`, keeps the splash open after the first frame until `adapter.hide(...)` is called.
  final bool holdManual;

  /// Optional reduced-motion override; defaults to `MediaQuery.maybeDisableAnimationsOf(context)`.
  final bool? reducedMotionOverride;

  @override
  State<NvSplashOverlay> createState() => _NvSplashOverlayState();
}

class _NvSplashOverlayState extends State<NvSplashOverlay> with SingleTickerProviderStateMixin {
  final GlobalKey _rootKey = GlobalKey(debugLabel: 'nv_splash_root');
  final GlobalKey _iconKey = GlobalKey(debugLabel: 'nv_splash_icon');
  final Object _bindingToken = Object();

  late final AnimationController _controller;
  late final Animation<double> _curved;

  SplashExitKind _activeExitKind = SplashExitKind.instant;
  double _targetScale = 1.0;

  @override
  void initState() {
    super.initState();
    _controller = AnimationController(vsync: this);
    _curved = CurvedAnimation(parent: _controller, curve: Curves.easeOutCubic);
    _controller.addStatusListener(_onAnimationStatus);

    _bindAdapter(widget.adapter);

    if (!widget.holdManual) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        widget.adapter.handleFirstFrame(holdManual: widget.holdManual);
      });
    }
  }

  @override
  void didUpdateWidget(covariant NvSplashOverlay oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.adapter, widget.adapter)) {
      _unbindAdapter(oldWidget.adapter);
      _bindAdapter(widget.adapter);
    }
  }

  @override
  void dispose() {
    _unbindAdapter(widget.adapter);
    _controller.removeStatusListener(_onAnimationStatus);
    _controller.dispose();
    super.dispose();
  }

  void _bindAdapter(FlutterSplashAdapter adapter) {
    adapter.addListener(_onAdapterChanged);
    adapter.attachOverlay(
      token: _bindingToken,
      onHide: _handleHideRequest,
      onQueryMetrics: _sampleMetrics,
    );
  }

  void _unbindAdapter(FlutterSplashAdapter adapter) {
    adapter.removeListener(_onAdapterChanged);
    adapter.detachOverlay(_bindingToken);
  }

  void _onAdapterChanged() {
    if (!mounted) return;
    if (widget.adapter.state() == SplashState.visible && _controller.value != 0.0) {
      _controller.reset();
      _activeExitKind = SplashExitKind.instant;
      _targetScale = 1.0;
    }
    setState(() {});
  }

  void _onAnimationStatus(AnimationStatus status) {
    if (status == AnimationStatus.completed) {
      widget.adapter.completeHide();
    }
  }

  bool _isReducedMotion() {
    final override = widget.reducedMotionOverride;
    if (override != null) return override;
    if (!mounted) return false;
    return MediaQuery.maybeDisableAnimationsOf(context) ?? false;
  }

  bool _handleHideRequest(SplashExit exit) {
    final reducedMotion = _isReducedMotion();
    final effectiveKind =
        (reducedMotion && exit.kind == SplashExitKind.scaleFade) ? SplashExitKind.fade : exit.kind;
    if (effectiveKind == SplashExitKind.instant || exit.durationMs == 0) {
      _controller.stop();
      _controller.value = 1.0;
      _activeExitKind = effectiveKind;
      _targetScale = 1.0;
      return false;
    }

    _activeExitKind = effectiveKind;
    _targetScale = effectiveKind == SplashExitKind.scaleFade
        ? exit.scaleX1000 / NvSplashPolicy.exitScaleIdentityX1000
        : 1.0;
    _controller.duration = Duration(milliseconds: exit.durationMs);
    _controller.forward(from: 0.0);
    return true;
  }

  SplashMetrics _sampleMetrics() {
    final rootContext = _rootKey.currentContext;
    final rootRender = rootContext?.findRenderObject();
    if (rootRender is! RenderBox || !rootRender.hasSize) {
      return SplashMetrics(
        visible: widget.adapter.state() != SplashState.hidden,
        hasIconRect: false,
        iconX: 0,
        iconY: 0,
        iconWidth: 0,
        iconHeight: 0,
        viewportWidth: 0,
        viewportHeight: 0,
      );
    }

    final viewportSize = rootRender.size;
    var hasIconRect = false;
    var iconX = 0.0;
    var iconY = 0.0;
    var iconWidth = 0.0;
    var iconHeight = 0.0;

    final iconContext = _iconKey.currentContext;
    final iconRender = iconContext?.findRenderObject();
    if (iconRender is RenderBox && iconRender.hasSize) {
      final offset = iconRender.localToGlobal(Offset.zero, ancestor: rootRender);
      hasIconRect = true;
      iconX = offset.dx;
      iconY = offset.dy;
      iconWidth = iconRender.size.width;
      iconHeight = iconRender.size.height;
    }

    return SplashMetrics(
      visible: widget.adapter.state() != SplashState.hidden,
      hasIconRect: hasIconRect,
      iconX: iconX,
      iconY: iconY,
      iconWidth: iconWidth,
      iconHeight: iconHeight,
      viewportWidth: viewportSize.width,
      viewportHeight: viewportSize.height,
    );
  }

  Widget? _resolveImage(bool isDark) {
    if (isDark) {
      return widget.darkImage ?? widget.image;
    }
    return widget.image;
  }

  @override
  Widget build(BuildContext context) {
    final currentState = widget.adapter.state();
    final isDark = MediaQuery.maybePlatformBrightnessOf(context) == Brightness.dark;
    final effectiveBg = isDark ? (widget.darkBackgroundColor ?? widget.backgroundColor) : widget.backgroundColor;
    final effectiveImage = _resolveImage(isDark);

    return Stack(
      key: _rootKey,
      fit: StackFit.passthrough,
      children: <Widget>[
        widget.child,
        if (currentState != SplashState.hidden)
          Positioned.fill(
            child: AnimatedBuilder(
              animation: _curved,
              builder: (BuildContext context, Widget? overlayChild) {
                final progress = currentState == SplashState.hiding ? _curved.value : 0.0;
                final opacity = (1.0 - progress).clamp(0.0, 1.0);
                final scale = _activeExitKind == SplashExitKind.scaleFade
                    ? 1.0 + (_targetScale - 1.0) * progress
                    : 1.0;

                return Opacity(
                  opacity: opacity,
                  child: ColoredBox(
                    color: effectiveBg,
                    child: Center(
                      child: effectiveImage == null
                          ? null
                          : SizedBox(
                              key: _iconKey,
                              width: widget.imageWidth,
                              child: Transform.scale(
                                scale: scale,
                                child: overlayChild,
                              ),
                            ),
                    ),
                  ),
                );
              },
              child: effectiveImage,
            ),
          ),
      ],
    );
  }
}
