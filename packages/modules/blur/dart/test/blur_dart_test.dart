import 'package:nve_blur_dart/nve_blur_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:test/test.dart';

void main() {
  test('BlurSurfaceTable mirror and NveBlurMaterial discriminants match Rust spec', () {
    expect(NveBlurTables.all, hasLength(1));
    expect(BlurSurfaceTable.key, constId('nve.blur_surface'));
    expect(NveBlurMaterial.ultraThin, 0);
    expect(NveBlurMaterial.thin, 1);
    expect(NveBlurMaterial.regular, 2);
    expect(NveBlurMaterial.thick, 3);
    expect(NveBlurMaterial.chrome, 4);
    expect(NveBlurMaterial.systemMaterial, 5);
  });

  test('nveBlurSigma scales material base sigma and clamps non-finite intensity', () {
    expect(nveBlurSigma(NveBlurMaterial.ultraThin, 1.0), 8.0);
    expect(nveBlurSigma(NveBlurMaterial.thick, 0.5), 15.0);
    expect(nveBlurSigma(NveBlurMaterial.regular, 0.0), 0.0);
    expect(nveBlurSigma(NveBlurMaterial.regular, -2.0), 0.0);
    expect(nveBlurSigma(NveBlurMaterial.regular, 3.0), 20.0);
    expect(nveBlurSigma(NveBlurMaterial.regular, double.nan), 20.0);
    expect(nveBlurSigma(99, 1.0), 20.0);
  });
}
