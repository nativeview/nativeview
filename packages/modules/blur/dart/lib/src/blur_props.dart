/// Pure-Dart blur material sigma mapping and intensity clamping over generated [NvBlurMaterial].
library;

import 'nv_blur_tables.generated.dart';

/// Base Gaussian blur sigma (logical px) matching Rust `nativeview_blur::BlurMaterial::css_blur_px()`.
double nvBlurBaseSigma(int material) => switch (material) {
      NvBlurMaterial.ultraThin => 6.0,
      NvBlurMaterial.thin => 10.0,
      NvBlurMaterial.regular => 16.0,
      NvBlurMaterial.thick => 24.0,
      NvBlurMaterial.chrome => 20.0,
      NvBlurMaterial.systemMaterial => 18.0,
      _ => 16.0,
    };

/// Clamps [intensity] into `[0.0, 1.0]`, defaulting non-finite values to `1.0` (matching
/// `nativeview-blur-web` and `nv_blur_apple_core`).
double nvBlurClampIntensity(double intensity) =>
    intensity.isFinite ? intensity.clamp(0.0, 1.0) : 1.0;

/// Resolves the effective Gaussian blur sigma for [material] and [intensity].
double nvBlurSigma(int material, double intensity) =>
    nvBlurBaseSigma(material) * nvBlurClampIntensity(intensity);
