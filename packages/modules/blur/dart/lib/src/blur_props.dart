/// Pure-Dart blur material sigma mapping and intensity clamping over generated [NveBlurMaterial].
library;

import 'nve_blur_tables.generated.dart';

/// Base Gaussian blur sigma (logical px) for each generated [NveBlurMaterial] wire value.
double nveBlurBaseSigma(int material) => switch (material) {
      NveBlurMaterial.ultraThin => 8.0,
      NveBlurMaterial.thin => 14.0,
      NveBlurMaterial.regular => 20.0,
      NveBlurMaterial.thick => 30.0,
      NveBlurMaterial.chrome => 24.0,
      NveBlurMaterial.systemMaterial => 20.0,
      _ => 20.0,
    };

/// Clamps [intensity] into `[0.0, 1.0]`, defaulting non-finite values to `1.0` (matching
/// `nve-blur-web` and `nve_blur_apple_core`).
double nveBlurClampIntensity(double intensity) =>
    intensity.isFinite ? intensity.clamp(0.0, 1.0) : 1.0;

/// Resolves the effective Gaussian blur sigma for [material] and [intensity].
double nveBlurSigma(int material, double intensity) =>
    nveBlurBaseSigma(material) * nveBlurClampIntensity(intensity);
