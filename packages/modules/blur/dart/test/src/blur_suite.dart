import 'package:nativeview_blur_dart/nativeview_blur_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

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
  c.eq(NvBlurTables.all.length, 1, 'NvBlurTables.all length');
  c.eq(BlurSurfaceTable.key, constId('nv.blur_surface'), 'BlurSurfaceTable.key');
  c.eq(NvBlurMaterial.ultraThin, 0, 'ultraThin discriminant');
  c.eq(NvBlurMaterial.thin, 1, 'thin discriminant');
  c.eq(NvBlurMaterial.regular, 2, 'regular discriminant');
  c.eq(NvBlurMaterial.thick, 3, 'thick discriminant');
  c.eq(NvBlurMaterial.chrome, 4, 'chrome discriminant');
  c.eq(NvBlurMaterial.systemMaterial, 5, 'systemMaterial discriminant');

  // Aligned with Rust `nativeview_blur::BlurMaterial::css_blur_px()`: 6/10/16/24/20/18.
  c.eq(nvBlurBaseSigma(NvBlurMaterial.ultraThin), 6.0, 'ultraThin base sigma');
  c.eq(nvBlurBaseSigma(NvBlurMaterial.thin), 10.0, 'thin base sigma');
  c.eq(nvBlurBaseSigma(NvBlurMaterial.regular), 16.0, 'regular base sigma');
  c.eq(nvBlurBaseSigma(NvBlurMaterial.thick), 24.0, 'thick base sigma');
  c.eq(nvBlurBaseSigma(NvBlurMaterial.chrome), 20.0, 'chrome base sigma');
  c.eq(nvBlurBaseSigma(NvBlurMaterial.systemMaterial), 18.0, 'systemMaterial base sigma');
  c.eq(nvBlurBaseSigma(99), 16.0, 'unknown material falls back to regular');

  c.eq(nvBlurSigma(NvBlurMaterial.ultraThin, 1.0), 6.0, 'ultraThin full intensity');
  c.eq(nvBlurSigma(NvBlurMaterial.thick, 0.5), 12.0, 'thick half intensity');
  c.eq(nvBlurSigma(NvBlurMaterial.regular, 0.0), 0.0, 'zero intensity');
  c.eq(nvBlurSigma(NvBlurMaterial.regular, -2.0), 0.0, 'negative intensity clamps to 0');
  c.eq(nvBlurSigma(NvBlurMaterial.regular, 3.0), 16.0, 'high intensity clamps to 1');
  c.eq(nvBlurSigma(NvBlurMaterial.regular, double.nan), 16.0, 'NaN intensity defaults to 1');
  c.eq(nvBlurSigma(NvBlurMaterial.chrome, double.infinity), 20.0, 'Inf intensity defaults to 1');
}
