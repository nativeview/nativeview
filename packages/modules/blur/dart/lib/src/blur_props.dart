/// Pure-Dart blur material sigma mapping and intensity clamping over generated [NveBlurMaterial].
library;

import 'nve_blur_tables.generated.dart';

/// Base Gaussian blur sigma (logical px) matching Rust `nve_blur::BlurMaterial::css_blur_px()`.
double nveBlurBaseSigma(int material) => switch (material) {
      NveBlurMaterial.ultraThin => 6.0,
      NveBlurMaterial.thin => 10.0,
      NveBlurMaterial.regular => 16.0,
      NveBlurMaterial.thick => 24.0,
      NveBlurMaterial.chrome => 20.0,
      NveBlurMaterial.systemMaterial => 18.0,
      _ => 16.0,
    };

/// Clamps [intensity] into `[0.0, 1.0]`, defaulting non-finite values to `1.0` (matching
/// `nve-blur-web` and `nve_blur_apple_core`).
double nveBlurClampIntensity(double intensity) =>
    intensity.isFinite ? intensity.clamp(0.0, 1.0) : 1.0;

/// Resolves the effective Gaussian blur sigma for [material] and [intensity].
double nveBlurSigma(int material, double intensity) =>
    nveBlurBaseSigma(material) * nveBlurClampIntensity(intensity);
