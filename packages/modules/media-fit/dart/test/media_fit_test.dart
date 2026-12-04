import 'package:nve_media_fit/nve_media_fit.dart';
import 'package:test/test.dart';

void main() {
  test('generated ImageFit and ImageSampling constants match Rust ABI', () {
    expect(NveImageFit.cover, 0);
    expect(NveImageFit.contain, 1);
    expect(NveImageFit.fill, 2);
    expect(NveImageFit.none, 3);
    expect(NveImageFit.scaleDown, 4);

    expect(NveImageSampling.auto, 0);
    expect(NveImageSampling.nearest, 1);
    expect(NveImageSampling.linear, 2);
    expect(NveImageSampling.high, 3);
  });

  test('NveImagePlacement.compute covers all fit modes and invalid inputs', () {
    const box = NveMediaRect.fromLTWH(10, 20, 100, 100);

    final cover = NveImagePlacement.compute(box, 200, 100, NveImageFit.cover)!;
    expect(cover.srcRect, const NveMediaRect.fromLTWH(50, 0, 100, 100));
    expect(cover.dstRect, box);

    final contain = NveImagePlacement.compute(box, 200, 100, NveImageFit.contain)!;
    expect(contain.srcRect, const NveMediaRect.fromLTWH(0, 0, 200, 100));
    expect(contain.dstRect, const NveMediaRect.fromLTWH(10, 45, 100, 50));

    final noneClip = NveImagePlacement.compute(
      const NveMediaRect.fromLTWH(0, 0, 100, 100),
      300,
      200,
      NveImageFit.none,
    )!;
    expect(noneClip.srcRect, const NveMediaRect.fromLTWH(100, 50, 100, 100));
    expect(noneClip.dstRect, const NveMediaRect.fromLTWH(0, 0, 100, 100));

    final smallScaleDown = NveImagePlacement.compute(
      const NveMediaRect.fromLTWH(0, 0, 100, 100),
      40,
      20,
      NveImageFit.scaleDown,
    )!;
    expect(smallScaleDown.dstRect, const NveMediaRect.fromLTWH(30, 40, 40, 20));

    expect(NveImagePlacement.compute(box, 0, 100, NveImageFit.cover), isNull);
    expect(NveImagePlacement.compute(box, double.nan, 100, NveImageFit.cover), isNull);
  });

  test('unclippedDestRect and resolveSamplingMode match Rust semantics', () {
    expect(
      NveImagePlacement.unclippedDestRect(100, 100, 200, 100, NveImageFit.cover),
      const NveMediaRect.fromLTWH(-50, 0, 200, 100),
    );
    expect(
      NveImagePlacement.unclippedDestRect(100, 100, 40, 20, NveImageFit.scaleDown),
      const NveMediaRect.fromLTWH(30, 40, 40, 20),
    );
    expect(
      resolveSamplingMode(NveImageSampling.auto, isExact: true, isMinifying: false),
      NveResolvedSampling.nearest,
    );
    expect(
      resolveSamplingMode(NveImageSampling.auto, isExact: false, isMinifying: true),
      NveResolvedSampling.trilinear,
    );
    expect(
      resolveSamplingMode(NveImageSampling.high, isExact: false, isMinifying: false),
      NveResolvedSampling.cubic,
    );
  });
}
