import 'package:nve_blur_dart/nve_blur_dart.dart';
import 'package:nve_host/nve_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class BlurCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');
}

void runBlurSuite(BlurCheck c) {
  c.eq(NveBlurTables.all.length, 1, 'NveBlurTables.all length');
  c.eq(BlurSurfaceTable.key, constId('nve.blur_surface'), 'BlurSurfaceTable.key');
  c.eq(NveBlurMaterial.ultraThin, 0, 'ultraThin discriminant');
  c.eq(NveBlurMaterial.thin, 1, 'thin discriminant');
  c.eq(NveBlurMaterial.regular, 2, 'regular discriminant');
  c.eq(NveBlurMaterial.thick, 3, 'thick discriminant');
  c.eq(NveBlurMaterial.chrome, 4, 'chrome discriminant');
  c.eq(NveBlurMaterial.systemMaterial, 5, 'systemMaterial discriminant');

  // Aligned with Rust `nve_blur::BlurMaterial::css_blur_px()`: 6/10/16/24/20/18.
  c.eq(nveBlurBaseSigma(NveBlurMaterial.ultraThin), 6.0, 'ultraThin base sigma');
  c.eq(nveBlurBaseSigma(NveBlurMaterial.thin), 10.0, 'thin base sigma');
  c.eq(nveBlurBaseSigma(NveBlurMaterial.regular), 16.0, 'regular base sigma');
  c.eq(nveBlurBaseSigma(NveBlurMaterial.thick), 24.0, 'thick base sigma');
  c.eq(nveBlurBaseSigma(NveBlurMaterial.chrome), 20.0, 'chrome base sigma');
  c.eq(nveBlurBaseSigma(NveBlurMaterial.systemMaterial), 18.0, 'systemMaterial base sigma');
  c.eq(nveBlurBaseSigma(99), 16.0, 'unknown material falls back to regular');

  c.eq(nveBlurSigma(NveBlurMaterial.ultraThin, 1.0), 6.0, 'ultraThin full intensity');
  c.eq(nveBlurSigma(NveBlurMaterial.thick, 0.5), 12.0, 'thick half intensity');
  c.eq(nveBlurSigma(NveBlurMaterial.regular, 0.0), 0.0, 'zero intensity');
  c.eq(nveBlurSigma(NveBlurMaterial.regular, -2.0), 0.0, 'negative intensity clamps to 0');
  c.eq(nveBlurSigma(NveBlurMaterial.regular, 3.0), 16.0, 'high intensity clamps to 1');
  c.eq(nveBlurSigma(NveBlurMaterial.regular, double.nan), 16.0, 'NaN intensity defaults to 1');
  c.eq(nveBlurSigma(NveBlurMaterial.chrome, double.infinity), 20.0, 'Inf intensity defaults to 1');
}
