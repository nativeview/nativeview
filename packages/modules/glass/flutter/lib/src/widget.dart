/// Standalone Flutter [StatefulWidget] (`NvGlass`) rendering Liquid Glass surfaces and
/// containers with zero `NvCanvasController` or Rust scene dependency (0 Hz at rest).
library;

import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:nativeview_glass_dart/nativeview_glass_dart.dart';

import 'effect.dart';

/// Standalone Flutter Liquid Glass container widget.
///
/// Renders a backdrop-blurred, saturated, tinted glass surface with a dual-angle specular rim
/// (and Impeller `liquid.frag` lens refraction when supported), clipping its backdrop to
/// [cornerRadius] and hosting [child] cleanly above the glass plate.
class NvGlass extends StatefulWidget {
  /// Creates a standalone Liquid Glass surface or container with ergonomic typed parameters.
  const NvGlass({
    super.key,
    this.variant = NvGlassVariant.regular,
    this.tint,
    this.blurSigma,
    this.cornerRadius = 16.0,
    this.continuousCorners = true,
    this.refraction = -1.0,
    this.specular = -1.0,
    this.interactive = false,
    this.mergeGroup = 0,
    this.mergeSpacing = nvGlassDefaultMergeSpacing,
    this.opacity = 1.0,
    this.width,
    this.height,
    this.preloadShader = true,
    this.child,
  }) : _explicitProps = null;

  /// Creates a standalone Liquid Glass surface from a prebuilt [GlassProps].
  const NvGlass.props({
    super.key,
    required GlassProps props,
    this.blurSigma,
    this.cornerRadius = 16.0,
    this.opacity = 1.0,
    this.width,
    this.height,
    this.preloadShader = true,
    this.child,
  })  : _explicitProps = props,
        variant = NvGlassVariant.regular,
        tint = null,
        continuousCorners = false,
        refraction = -1.0,
        specular = -1.0,
        interactive = false,
        mergeGroup = 0,
        mergeSpacing = nvGlassDefaultMergeSpacing;

  final GlassProps? _explicitProps;

  /// Glass material variant ([NvGlassVariant.regular], [NvGlassVariant.clear],
  /// [NvGlassVariant.tinted], or [NvGlassVariant.container]).
  final int variant;

  /// Optional tint color blended into the glass body.
  final Color? tint;

  /// Optional explicit Gaussian blur sigma override in logical pixels (defaults to variant policy).
  final double? blurSigma;

  /// Corner radius in logical pixels.
  final double cornerRadius;

  /// Enables G2 continuous corner flags when supported.
  final bool continuousCorners;

  /// Lens refraction strength in `0.0..=1.0` (`< 0.0` uses variant default).
  final double refraction;

  /// Specular rim highlight intensity in `0.0..=1.0` (`< 0.0` uses variant default).
  final double specular;

  /// Enables interactive specular boost.
  final bool interactive;

  /// Optional merge group ID (`0` = standalone).
  final int mergeGroup;

  /// Merge proximity spacing in logical pixels.
  final double mergeSpacing;

  /// Surface opacity in `0.0..=1.0`.
  final double opacity;

  /// Optional explicit logical width.
  final double? width;

  /// Optional explicit logical height.
  final double? height;

  /// Whether to asynchronously preload the Impeller `liquid.frag` shader when supported.
  final bool preloadShader;

  /// Child widget rendered above the glass material.
  final Widget? child;

  /// Resolves effective [GlassProps] from either [NvGlass.props] or ergonomic widget fields.
  GlassProps get resolvedProps {
    final explicit = _explicitProps;
    if (explicit != null) return explicit;
    return GlassProps.fromOptions(
      variant: variant,
      tint: tint != null ? flutterColorToRgba(tint!) : null,
      cornerRadius: cornerRadius,
      continuousCorners: continuousCorners,
      refraction: refraction,
      specular: specular,
      interactive: interactive,
      mergeGroup: mergeGroup,
      mergeSpacing: mergeSpacing,
    );
  }

  @override
  State<NvGlass> createState() => _NvGlassState();
}

class _NvGlassState extends State<NvGlass> {
  ui.FragmentProgram? _program;
  bool _programLoadStarted = false;

  @override
  void initState() {
    super.initState();
    if (widget.preloadShader && ui.ImageFilter.isShaderFilterSupported) {
      _loadShader();
    }
  }

  void _loadShader() {
    if (_programLoadStarted) return;
    _programLoadStarted = true;
    ui.FragmentProgram.fromAsset(kGlassShaderAsset).then((program) {
      if (!mounted) return;
      setState(() {
        _program = program;
      });
    }).catchError((_) {
      // Headless or asset-less test host: stay on clean blur + rim fallback.
    });
  }

  @override
  Widget build(BuildContext context) {
    final props = widget.resolvedProps;
    final clampedOpacity = widget.opacity.isFinite ? widget.opacity.clamp(0.0, 1.0) : 1.0;

    Widget content;
    if (props.isContainer || clampedOpacity <= 0.001) {
      content = widget.child ?? const SizedBox.shrink();
    } else {
      final optics = props.optics;
      final explicitBlur = widget.blurSigma;
      final effectiveBlur = (explicitBlur != null && explicitBlur.isFinite && explicitBlur >= 0.0)
          ? explicitBlur
          : optics.blurSigma;
      final effectiveTint = props.effectiveTint;
      final tintColor = effectiveTint != null ? rgbaToFlutterColor(effectiveTint) : null;
      final rawRadius = (props.cornerRadiusOverride.isFinite && props.cornerRadiusOverride >= 0.0)
          ? props.cornerRadiusOverride
          : widget.cornerRadius;
      final safeRadius = rawRadius.isFinite && rawRadius > 0.0 ? rawRadius : 0.0;

      final filter = buildGlassFallbackImageFilter(
        effectiveBlurSigma: effectiveBlur,
        saturation: optics.saturation,
      );

      final glassSurface = Stack(
        fit: StackFit.passthrough,
        children: <Widget>[
          Positioned.fill(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final w = constraints.hasBoundedWidth ? constraints.maxWidth : 0.0;
                final h = constraints.hasBoundedHeight ? constraints.maxHeight : 0.0;
                final clampedR = clampGlassCornerRadius(safeRadius, w, h);
                final shaderFilter = (w > 0.0 && h > 0.0)
                    ? buildGlassShaderImageFilter(
                        program: _program,
                        props: props,
                        optics: optics,
                        rect: Rect.fromLTWH(0.0, 0.0, w, h),
                        clampedRadius: clampedR,
                        effectiveBlurSigma: effectiveBlur,
                        effectiveTintColor: tintColor,
                      )
                    : null;
                final activeFilter = shaderFilter ?? filter;
                return BackdropFilter(
                  filter: activeFilter,
                  child: shaderFilter != null
                      ? const SizedBox.expand()
                      : CustomPaint(
                          painter: _NvGlassOverlayPainter(
                            clampedRadius: clampedR,
                            baseTintAlpha: optics.baseTintAlpha,
                            tintColor: tintColor,
                            specular: optics.specular,
                          ),
                        ),
                );
              },
            ),
          ),
          if (widget.child != null) widget.child!,
        ],
      );

      content = safeRadius > 0.0
          ? ClipRRect(
              borderRadius: BorderRadius.circular(safeRadius),
              child: glassSurface,
            )
          : ClipRect(child: glassSurface);
    }

    if (clampedOpacity < 0.999) {
      content = Opacity(opacity: clampedOpacity, child: content);
    }
    if (widget.width != null || widget.height != null) {
      content = SizedBox(width: widget.width, height: widget.height, child: content);
    }
    return content;
  }
}

final class _NvGlassOverlayPainter extends CustomPainter {
  _NvGlassOverlayPainter({
    required this.clampedRadius,
    required this.baseTintAlpha,
    required this.tintColor,
    required this.specular,
  });

  final double clampedRadius;
  final double baseTintAlpha;
  final Color? tintColor;
  final double specular;

  final Paint _washPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _rimPaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0.0 || size.height <= 0.0) return;
    paintGlassOverlay(
      canvas: canvas,
      rect: Offset.zero & size,
      clampedRadius: clampedRadius,
      baseTintAlpha: baseTintAlpha,
      effectiveTintColor: tintColor,
      specular: specular,
      washPaint: _washPaint,
      rimPaint: _rimPaint,
    );
  }

  @override
  bool shouldRepaint(_NvGlassOverlayPainter oldDelegate) =>
      clampedRadius != oldDelegate.clampedRadius ||
      baseTintAlpha != oldDelegate.baseTintAlpha ||
      tintColor != oldDelegate.tintColor ||
      specular != oldDelegate.specular;
}
