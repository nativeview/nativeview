import 'package:nativeview_glass_dart/nativeview_glass_dart.dart';
import 'package:test/test.dart';

void main() {
  test('sanitizes glass variants, spacing, and resolves optics', () {
    expect(sanitizeGlassVariant(0), NvGlassVariant.regular);
    expect(sanitizeGlassVariant(1), NvGlassVariant.clear);
    expect(sanitizeGlassVariant(2), NvGlassVariant.tinted);
    expect(sanitizeGlassVariant(3), NvGlassVariant.container);
    expect(sanitizeGlassVariant(99), NvGlassVariant.regular);

    expect(sanitizeGlassSpacing(-1.0), NvGlassPolicy.glassDefaultMergeSpacingPx.toDouble());
    expect(sanitizeGlassSpacing(999.0), NvGlassPolicy.glassMaxMergeSpacingPx.toDouble());

    final clear = resolveGlassOptics(NvGlassVariant.clear, -1.0, -1.0);
    final regular = resolveGlassOptics(NvGlassVariant.regular, -1.0, -1.0, interactive: true);
    final container = resolveGlassOptics(NvGlassVariant.container, -1.0, -1.0);

    expect(clear.blurSigma, lessThan(regular.blurSigma));
    expect(regular.specular, greaterThan(0.85));
    expect(container.blurSigma, 0.0);
    expect(clampGlassCornerRadius(999.0, 120.0, 48.0), 24.0);
  });
}
