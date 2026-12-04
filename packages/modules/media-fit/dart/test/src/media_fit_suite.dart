import 'package:nve_media_fit/nve_media_fit.dart';

final class MediaFitCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = [];

  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }
}

void runMediaFitSuite(MediaFitCheck c) {
  // Generated ImageFit & ImageSampling constants match Rust ABI.
  c.eq(NveImageFit.cover, 0, 'NveImageFit.cover');
  c.eq(NveImageFit.contain, 1, 'NveImageFit.contain');
  c.eq(NveImageFit.fill, 2, 'NveImageFit.fill');
  c.eq(NveImageFit.none, 3, 'NveImageFit.none');
  c.eq(NveImageFit.scaleDown, 4, 'NveImageFit.scaleDown');

  c.eq(NveImageSampling.auto, 0, 'NveImageSampling.auto');
  c.eq(NveImageSampling.nearest, 1, 'NveImageSampling.nearest');
  c.eq(NveImageSampling.linear, 2, 'NveImageSampling.linear');
  c.eq(NveImageSampling.high, 3, 'NveImageSampling.high');

  // NveImagePlacement.compute covers all 5 fit modes and overflow / NaN guards.
  const box = NveMediaRect.fromLTWH(10, 20, 100, 100);
  final cover = NveImagePlacement.compute(box, 200, 100, NveImageFit.cover)!;
  c.eq(cover.srcRect, const NveMediaRect.fromLTWH(50, 0, 100, 100), 'cover.srcRect');
  c.eq(cover.dstRect, box, 'cover.dstRect');

  final contain = NveImagePlacement.compute(box, 200, 100, NveImageFit.contain)!;
  c.eq(contain.srcRect, const NveMediaRect.fromLTWH(0, 0, 200, 100), 'contain.srcRect');
  c.eq(contain.dstRect, const NveMediaRect.fromLTWH(10, 45, 100, 50), 'contain.dstRect');

  final fill = NveImagePlacement.compute(
    const NveMediaRect.fromLTWH(10, 20, 100, 60),
    200,
    100,
    NveImageFit.fill,
  )!;
  c.eq(fill.srcRect, const NveMediaRect.fromLTWH(0, 0, 200, 100), 'fill.srcRect');
  c.eq(fill.dstRect, const NveMediaRect.fromLTWH(10, 20, 100, 60), 'fill.dstRect');

  final noneClip = NveImagePlacement.compute(
    const NveMediaRect.fromLTWH(0, 0, 100, 100),
    300,
    200,
    NveImageFit.none,
  )!;
  c.eq(noneClip.srcRect, const NveMediaRect.fromLTWH(100, 50, 100, 100), 'noneClip.srcRect');
  c.eq(noneClip.dstRect, const NveMediaRect.fromLTWH(0, 0, 100, 100), 'noneClip.dstRect');

  final smallScaleDown = NveImagePlacement.compute(
    const NveMediaRect.fromLTWH(0, 0, 100, 100),
    40,
    20,
    NveImageFit.scaleDown,
  )!;
  c.eq(smallScaleDown.dstRect, const NveMediaRect.fromLTWH(30, 40, 40, 20), 'scaleDown small');

  final largeScaleDown = NveImagePlacement.compute(
    const NveMediaRect.fromLTWH(0, 0, 100, 100),
    200,
    100,
    NveImageFit.scaleDown,
  )!;
  c.eq(largeScaleDown.dstRect, const NveMediaRect.fromLTWH(0, 25, 100, 50), 'scaleDown large');

  c.eq(NveImagePlacement.compute(box, 0, 100, NveImageFit.cover), null, 'zero imgW');
  c.eq(NveImagePlacement.compute(box, double.nan, 100, NveImageFit.cover), null, 'NaN imgW');
  c.eq(NveImagePlacement.compute(box, double.infinity, 100, NveImageFit.cover), null, 'Inf imgW');
  c.eq(
    NveImagePlacement.compute(
      const NveMediaRect.fromLTWH(double.maxFinite, 0, double.maxFinite, 100),
      100,
      100,
      NveImageFit.none,
    ),
    null,
    'overflow none rejected',
  );
  c.eq(
    NveImagePlacement.compute(
      const NveMediaRect.fromLTWH(0, 0, double.maxFinite, 100),
      1e-30,
      50,
      NveImageFit.cover,
    ),
    null,
    'MAX/1e-30 cover overflow rejected',
  );

  // unclippedDestRect.
  c.eq(
    NveImagePlacement.unclippedDestRect(100, 100, 200, 100, NveImageFit.cover),
    const NveMediaRect.fromLTWH(-50, 0, 200, 100),
    'unclipped cover',
  );
  c.eq(
    NveImagePlacement.unclippedDestRect(100, 100, 40, 20, NveImageFit.scaleDown),
    const NveMediaRect.fromLTWH(30, 40, 40, 20),
    'unclipped scaleDown',
  );
  c.eq(
    NveImagePlacement.unclippedDestRect(double.maxFinite, 100, 1e-30, 50, NveImageFit.cover),
    null,
    'unclipped MAX/1e-30 overflow rejected',
  );

  // computeScaledDimensions.
  c.eq(computeScaledDimensions(4000, 2000, 512), (512, 256), 'scale landscape');
  c.eq(computeScaledDimensions(2000, 4000, 512), (256, 512), 'scale portrait');
  c.eq(computeScaledDimensions(100, 50, 512), (100, 50), 'no upscale');
  c.eq(computeScaledDimensions(100, 50, 0), (100, 50), 'maxEdge 0');
  c.eq(computeScaledDimensions(10000, 1, 64), (64, 1), 'min 1px floor');

  // resolveSamplingMode.
  c.eq(
    resolveSamplingMode(NveImageSampling.nearest, isExact: false, isMinifying: true),
    NveResolvedSampling.nearest,
    'sampling nearest',
  );
  c.eq(
    resolveSamplingMode(NveImageSampling.auto, isExact: true, isMinifying: false),
    NveResolvedSampling.nearest,
    'sampling auto exact',
  );
  c.eq(
    resolveSamplingMode(NveImageSampling.auto, isExact: false, isMinifying: true),
    NveResolvedSampling.trilinear,
    'sampling auto minifying',
  );
  c.eq(
    resolveSamplingMode(NveImageSampling.auto, isExact: false, isMinifying: false),
    NveResolvedSampling.linear,
    'sampling auto magnifying',
  );
  c.eq(
    resolveSamplingMode(NveImageSampling.high, isExact: false, isMinifying: false),
    NveResolvedSampling.cubic,
    'sampling high magnifying',
  );
}
