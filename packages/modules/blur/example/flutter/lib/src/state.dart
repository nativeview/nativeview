/// Pure showcase state, material metadata, tint presets, corner curve options,
/// and backdrop geometry matching `packages/modules/blur/example/src/state.rs`.
library;

import 'dart:ui' show Color, Rect;

import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Packs RGBA channels into NativeView little-endian `r | g << 8 | b << 16 | a << 24`.
int packRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// All 6 `NvBlurMaterial` tiers exercised by the showcase.
enum ShowcaseMaterial {
  ultraThin(NvBlurMaterial.ultraThin, 'Ultra Thin', 'material-ultra-thin'),
  thin(NvBlurMaterial.thin, 'Thin', 'material-thin'),
  regular(NvBlurMaterial.regular, 'Regular', 'material-regular'),
  thick(NvBlurMaterial.thick, 'Thick', 'material-thick'),
  chrome(NvBlurMaterial.chrome, 'Chrome', 'material-chrome'),
  system(NvBlurMaterial.systemMaterial, 'System', 'material-system');

  const ShowcaseMaterial(this.wireValue, this.label, this.keyName);

  final int wireValue;
  final String label;
  final String keyName;

  double get baseSigma => nvBlurBaseSigma(wireValue);

  ShowcaseMaterial get next =>
      ShowcaseMaterial.values[(index + 1) % ShowcaseMaterial.values.length];
}

/// Translucent tint presets matching the Rust showcase.
enum ShowcaseTint {
  clear('None', 'tint-none', null),
  frostedLight('Frosted Light', 'tint-frosted', (241, 245, 249, 46)),
  deepIndigo('Deep Indigo', 'tint-indigo', (49, 46, 129, 112)),
  warmAmber('Warm Amber', 'tint-amber', (217, 119, 6, 84));

  const ShowcaseTint(this.label, this.keyName, this._rgba);

  final String label;
  final String keyName;
  final (int, int, int, int)? _rgba;

  int? get packedRgba {
    final c = _rgba;
    return c == null ? null : packRgba(c.$1, c.$2, c.$3, c.$4);
  }

  Color? get color {
    final c = _rgba;
    return c == null ? null : Color.fromARGB(c.$4, c.$1, c.$2, c.$3);
  }

  Color get swatchColor {
    final c = _rgba;
    return c == null
        ? const Color(0x00000000)
        : Color.fromARGB(215, c.$1, c.$2, c.$3);
  }
}

/// Corner curve modes matching `VisualTable.cornerCurve` (`NvCornerCurve`).
enum ShowcaseCornerCurve {
  circular('Circular', 'curve-circular', NvCornerCurve.circular),
  continuous('Continuous', 'curve-continuous', NvCornerCurve.continuous);

  const ShowcaseCornerCurve(this.label, this.keyName, this.wireValue);

  final String label;
  final String keyName;
  final int wireValue;

  bool get isContinuous => this == ShowcaseCornerCurve.continuous;
}

/// One vibrant backdrop shape drawn behind the blur surface.
final class BackdropShapeSpec {
  const BackdropShapeSpec({
    required this.rect,
    required this.radius,
    required this.packedColor,
  });

  final Rect rect;
  final double radius;
  final int packedColor;
}

/// Reference stage geometry and vibrant layered shapes matching `packages/modules/blur/example/src/state.rs`.
abstract final class ShowcaseBackdrop {
  static const double referenceWidth = 680.0;
  static const double referenceHeight = 240.0;
  static final int stageBackground = packRgba(15, 23, 42);

  static final List<BackdropShapeSpec> shapes = <BackdropShapeSpec>[
    BackdropShapeSpec(
      rect: const Rect.fromLTWH(24, 20, 170, 170),
      radius: 85,
      packedColor: packRgba(6, 182, 212),
    ),
    BackdropShapeSpec(
      rect: const Rect.fromLTWH(178, 66, 200, 132),
      radius: 28,
      packedColor: packRgba(236, 72, 153),
    ),
    BackdropShapeSpec(
      rect: const Rect.fromLTWH(350, 16, 180, 180),
      radius: 90,
      packedColor: packRgba(245, 158, 11),
    ),
    BackdropShapeSpec(
      rect: const Rect.fromLTWH(484, 84, 172, 124),
      radius: 32,
      packedColor: packRgba(99, 102, 241),
    ),
    BackdropShapeSpec(
      rect: const Rect.fromLTWH(108, 162, 464, 38),
      radius: 19,
      packedColor: packRgba(16, 185, 129),
    ),
  ];
}

/// Immutable blur showcase configuration.
final class BlurShowcaseConfig {
  const BlurShowcaseConfig({
    this.material = ShowcaseMaterial.regular,
    this.intensity = 1.0,
    this.tint = ShowcaseTint.frostedLight,
    this.cornerCurve = ShowcaseCornerCurve.continuous,
    this.cornerRadius = 24.0,
  });

  final ShowcaseMaterial material;
  final double intensity;
  final ShowcaseTint tint;
  final ShowcaseCornerCurve cornerCurve;
  final double cornerRadius;

  double get clampedIntensity => nvBlurClampIntensity(intensity);

  double get effectiveSigma => nvBlurSigma(material.wireValue, intensity);

  BlurShowcaseConfig copyWith({
    ShowcaseMaterial? material,
    double? intensity,
    ShowcaseTint? tint,
    ShowcaseCornerCurve? cornerCurve,
    double? cornerRadius,
  }) =>
      BlurShowcaseConfig(
        material: material ?? this.material,
        intensity: intensity ?? this.intensity,
        tint: tint ?? this.tint,
        cornerCurve: cornerCurve ?? this.cornerCurve,
        cornerRadius: cornerRadius ?? this.cornerRadius,
      );

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is BlurShowcaseConfig &&
          material == other.material &&
          intensity == other.intensity &&
          tint == other.tint &&
          cornerCurve == other.cornerCurve &&
          cornerRadius == other.cornerRadius;

  @override
  int get hashCode =>
      Object.hash(material, intensity, tint, cornerCurve, cornerRadius);
}
