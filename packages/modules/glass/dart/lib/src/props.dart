import 'dart:math' as math;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_glass_optics_policy.generated.dart';
import 'nv_glass_policy.generated.dart';
import 'nv_glass_tables.generated.dart';

/// Resolved Liquid Glass optical parameters derived from single-source [NvGlassPolicy].
final class GlassOptics {
  const GlassOptics({
    required this.blurSigma,
    required this.saturation,
    required this.brightness,
    required this.refraction,
    required this.displacementPx,
    required this.specular,
    required this.baseTintAlpha,
    required this.chromaticAberration,
  });

  final double blurSigma;
  final double saturation;
  final double brightness;
  final double refraction;
  final double displacementPx;
  final double specular;
  final double baseTintAlpha;
  final double chromaticAberration;

  static const GlassOptics zero = GlassOptics(
    blurSigma: 0.0,
    saturation: 1.0,
    brightness: 1.0,
    refraction: 0.0,
    displacementPx: 0.0,
    specular: 0.0,
    baseTintAlpha: 0.0,
    chromaticAberration: 0.0,
  );
}

/// Default container merge spacing in logical px from single-source [NvGlassPolicy].
const double nvGlassDefaultMergeSpacing = NvGlassPolicy.glassDefaultMergeSpacingPx + 0.0;

/// Decoded `nv.glass` row paired with resolved optics.
final class GlassProps {
  const GlassProps({
    this.variant = NvGlassVariant.regular,
    this.flags = 0,
    this.tint,
    this.refraction = -1.0,
    this.specular = -1.0,
    this.cornerRadiusOverride = -1.0,
    this.mergeGroup = 0,
    this.mergeSpacing = nvGlassDefaultMergeSpacing,
  });

  /// Constructs [GlassProps] from ergonomic typed options without a [TableReader].
  factory GlassProps.fromOptions({
    int variant = NvGlassVariant.regular,
    Rgba? tint,
    double cornerRadius = -1.0,
    bool continuousCorners = true,
    double refraction = -1.0,
    double specular = -1.0,
    bool interactive = false,
    int mergeGroup = 0,
    double mergeSpacing = -1.0,
  }) {
    var flags = 0;
    if (interactive) flags |= NvGlassPolicy.glassFlagInteractive;
    if (continuousCorners) flags |= NvGlassPolicy.glassFlagContinuousCorners;
    return GlassProps(
      variant: sanitizeGlassVariant(variant),
      flags: flags,
      tint: tint,
      refraction: refraction,
      specular: specular,
      cornerRadiusOverride: cornerRadius,
      mergeGroup: mergeGroup,
      mergeSpacing: sanitizeGlassSpacing(mergeSpacing),
    );
  }

  final int variant;
  final int flags;
  final Rgba? tint;
  final double refraction;
  final double specular;
  final double cornerRadiusOverride;
  final int mergeGroup;
  final double mergeSpacing;

  bool get isContainer => variant == NvGlassVariant.container;
  bool get isInteractive => (flags & NvGlassPolicy.glassFlagInteractive) != 0;
  bool get forcesContinuousCorners => (flags & NvGlassPolicy.glassFlagContinuousCorners) != 0;

  GlassOptics get optics => resolveGlassOptics(variant, refraction, specular, interactive: isInteractive);

  /// Effective tint color (returns default frost tint for [NvGlassVariant.tinted] when unset).
  Rgba? get effectiveTint {
    final t = tint;
    if (t != null && t.a > 0) return t;
    if (variant == NvGlassVariant.tinted) {
      return const Rgba(0x40F9F5F1);
    }
    return null;
  }

  /// Resolves corner radius using explicit `nv.glass` override or `nv.visual` border radius.
  double resolvedCornerRadius(double visualRadius, double width, double height) {
    final raw = (cornerRadiusOverride.isFinite && cornerRadiusOverride >= 0.0)
        ? cornerRadiusOverride
        : visualRadius;
    return clampGlassCornerRadius(raw, width, height);
  }

  static GlassProps decode(TableReader table, int row) {
    final rawVar = table.enumValue(row, GlassTable.variant);
    final flags = table.u32(row, GlassTable.glassFlags);
    final tint = table.optColor(row, GlassTable.tint);
    final ref = table.f32(row, GlassTable.refraction);
    final spec = table.f32(row, GlassTable.specular);
    final rOverride = table.f32(row, GlassTable.cornerRadius);
    final mergeGroup = table.u32(row, GlassTable.mergeGroup);
    final mergeSpacing = sanitizeGlassSpacing(table.f32(row, GlassTable.mergeSpacing));
    return GlassProps(
      variant: sanitizeGlassVariant(rawVar),
      flags: flags,
      tint: tint,
      refraction: ref,
      specular: spec,
      cornerRadiusOverride: rOverride,
      mergeGroup: mergeGroup,
      mergeSpacing: mergeSpacing,
    );
  }

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GlassProps &&
          variant == other.variant &&
          flags == other.flags &&
          tint == other.tint &&
          refraction == other.refraction &&
          specular == other.specular &&
          cornerRadiusOverride == other.cornerRadiusOverride &&
          mergeGroup == other.mergeGroup &&
          mergeSpacing == other.mergeSpacing;

  @override
  int get hashCode => Object.hash(
        variant,
        flags,
        tint,
        refraction,
        specular,
        cornerRadiusOverride,
        mergeGroup,
        mergeSpacing,
      );
}

int sanitizeGlassVariant(int raw) {
  if (raw >= NvGlassVariant.regular && raw <= NvGlassVariant.container) {
    return raw;
  }
  return NvGlassVariant.regular;
}

double sanitizeGlassSpacing(double raw) {
  if (!raw.isFinite || raw < 0.0) {
    return NvGlassPolicy.glassDefaultMergeSpacingPx.toDouble();
  }
  return math.min(raw, NvGlassPolicy.glassMaxMergeSpacingPx.toDouble());
}

double clampGlassCornerRadius(double radius, double width, double height) {
  if (!radius.isFinite || radius <= 0.0 || !width.isFinite || !height.isFinite || width <= 0.0 || height <= 0.0) {
    return 0.0;
  }
  return math.min(radius, 0.5 * math.min(width, height));
}

double _sanitizeUnit(double raw, double fallback) {
  if (!raw.isFinite || raw < 0.0) return fallback;
  return raw.clamp(0.0, 1.0);
}

GlassOptics resolveGlassOptics(
  int variant,
  double refractionOverride,
  double specularOverride, {
  bool interactive = false,
}) {
  final v = sanitizeGlassVariant(variant);
  if (v == NvGlassVariant.container) return GlassOptics.zero;

  final double blur;
  final double sat;
  final double defRef;
  final double defSpec;
  final double wash;
  final double ca;
  switch (v) {
    case NvGlassVariant.clear:
      blur = NvGlassOpticsPolicy.glassClearBlurPx.toDouble();
      sat = NvGlassOpticsPolicy.glassClearSaturationPct / 100.0;
      defRef = NvGlassOpticsPolicy.glassClearRefractionPct / 100.0;
      defSpec = NvGlassOpticsPolicy.glassClearSpecularPct / 100.0;
      wash = 0.06;
      ca = 0.09;
    case NvGlassVariant.tinted:
      blur = NvGlassOpticsPolicy.glassTintedBlurPx.toDouble();
      sat = NvGlassOpticsPolicy.glassTintedSaturationPct / 100.0;
      defRef = NvGlassOpticsPolicy.glassTintedRefractionPct / 100.0;
      defSpec = NvGlassOpticsPolicy.glassTintedSpecularPct / 100.0;
      wash = 0.26;
      ca = 0.05;
    default:
      blur = NvGlassOpticsPolicy.glassRegularBlurPx.toDouble();
      sat = NvGlassOpticsPolicy.glassRegularSaturationPct / 100.0;
      defRef = NvGlassOpticsPolicy.glassRegularRefractionPct / 100.0;
      defSpec = NvGlassOpticsPolicy.glassRegularSpecularPct / 100.0;
      wash = 0.14;
      ca = 0.07;
  }
  final ref = _sanitizeUnit(refractionOverride, defRef);
  final spec = math.min(1.0, _sanitizeUnit(specularOverride, defSpec) + (interactive ? 0.10 : 0.0));
  return GlassOptics(
    blurSigma: blur,
    saturation: sat,
    brightness: interactive ? 1.07 : 1.04,
    refraction: ref,
    displacementPx: ref * NvGlassOpticsPolicy.glassMaxDisplacementPx,
    specular: spec,
    baseTintAlpha: wash,
    chromaticAberration: ca,
  );
}
