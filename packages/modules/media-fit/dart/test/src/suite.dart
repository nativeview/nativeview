import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart';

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
  c.eq(NvImageFit.cover, 0, 'NvImageFit.cover');
  c.eq(NvImageFit.contain, 1, 'NvImageFit.contain');
  c.eq(NvImageFit.fill, 2, 'NvImageFit.fill');
  c.eq(NvImageFit.none, 3, 'NvImageFit.none');
  c.eq(NvImageFit.scaleDown, 4, 'NvImageFit.scaleDown');

  c.eq(NvImageSampling.auto, 0, 'NvImageSampling.auto');
  c.eq(NvImageSampling.nearest, 1, 'NvImageSampling.nearest');
  c.eq(NvImageSampling.linear, 2, 'NvImageSampling.linear');
  c.eq(NvImageSampling.high, 3, 'NvImageSampling.high');

  // NvImagePlacement.compute covers all 5 fit modes and overflow / NaN guards.
  const box = NvMediaRect.fromLTWH(10, 20, 100, 100);
  final cover = NvImagePlacement.compute(box, 200, 100, NvFraming(NvImageFit.cover))!;
  c.eq(cover.srcRect, const NvMediaRect.fromLTWH(50, 0, 100, 100), 'cover.srcRect');
  c.eq(cover.dstRect, box, 'cover.dstRect');

  final contain = NvImagePlacement.compute(box, 200, 100, NvFraming(NvImageFit.contain))!;
  c.eq(contain.srcRect, const NvMediaRect.fromLTWH(0, 0, 200, 100), 'contain.srcRect');
  c.eq(contain.dstRect, const NvMediaRect.fromLTWH(10, 45, 100, 50), 'contain.dstRect');

  final fill = NvImagePlacement.compute(
    const NvMediaRect.fromLTWH(10, 20, 100, 60),
    200,
    100,
    NvFraming(NvImageFit.fill),
  )!;
  c.eq(fill.srcRect, const NvMediaRect.fromLTWH(0, 0, 200, 100), 'fill.srcRect');
  c.eq(fill.dstRect, const NvMediaRect.fromLTWH(10, 20, 100, 60), 'fill.dstRect');

  final noneClip = NvImagePlacement.compute(
    const NvMediaRect.fromLTWH(0, 0, 100, 100),
    300,
    200,
    NvFraming(NvImageFit.none),
  )!;
  c.eq(noneClip.srcRect, const NvMediaRect.fromLTWH(100, 50, 100, 100), 'noneClip.srcRect');
  c.eq(noneClip.dstRect, const NvMediaRect.fromLTWH(0, 0, 100, 100), 'noneClip.dstRect');

  final smallScaleDown = NvImagePlacement.compute(
    const NvMediaRect.fromLTWH(0, 0, 100, 100),
    40,
    20,
    NvFraming(NvImageFit.scaleDown),
  )!;
  c.eq(smallScaleDown.dstRect, const NvMediaRect.fromLTWH(30, 40, 40, 20), 'scaleDown small');

  final largeScaleDown = NvImagePlacement.compute(
    const NvMediaRect.fromLTWH(0, 0, 100, 100),
    200,
    100,
    NvFraming(NvImageFit.scaleDown),
  )!;
  c.eq(largeScaleDown.dstRect, const NvMediaRect.fromLTWH(0, 25, 100, 50), 'scaleDown large');

  c.eq(NvImagePlacement.compute(box, 0, 100, NvFraming(NvImageFit.cover)), null, 'zero imgW');
  c.eq(NvImagePlacement.compute(box, double.nan, 100, NvFraming(NvImageFit.cover)), null, 'NaN imgW');
  c.eq(NvImagePlacement.compute(box, double.infinity, 100, NvFraming(NvImageFit.cover)), null, 'Inf imgW');
  c.eq(
    NvImagePlacement.compute(
      const NvMediaRect.fromLTWH(double.maxFinite, 0, double.maxFinite, 100),
      100,
      100,
      NvFraming(NvImageFit.none),
    ),
    null,
    'overflow none rejected',
  );
  c.eq(
    NvImagePlacement.compute(
      const NvMediaRect.fromLTWH(0, 0, double.maxFinite, 100),
      1e-30,
      50,
      NvFraming(NvImageFit.cover),
    ),
    null,
    'MAX/1e-30 cover overflow rejected',
  );

  // Whole-image rect, view boxes and positions.
  c.eq(cover.imageRect, const NvMediaRect.fromLTWH(-40, 20, 200, 100), 'cover.imageRect');
  const half = NvFraming(
    NvImageFit.cover,
    position: NvObjectPosition(0, 0.5),
    viewBox: NvViewBox(0.5, 0, 0.5, 1),
  );
  final right = NvImagePlacement.compute(const NvMediaRect.fromLTWH(0, 0, 100, 50), 200, 100, half)!;
  c.eq(right.srcRect, const NvMediaRect.fromLTWH(100, 25, 100, 50), 'view box src');
  c.eq(right.imageRect, const NvMediaRect.fromLTWH(-100, -25, 200, 100), 'view box image');
  c.eq(half.isPlain, false, 'view box not plain');
  c.eq(const NvFraming(NvImageFit.fill).isPlain, true, 'bare fit plain');
  c.eq(half.viewBox.decodeTarget(200, 100), (400.0, 100.0), 'decode target');
  c.eq(
    NvImagePlacement.compute(box, 200, 100, const NvFraming(NvImageFit.cover, viewBox: NvViewBox(0, 0, 0, 1))),
    null,
    'empty view box',
  );
  c.eq(
    NvImagePlacement.compute(box, 200, 100, const NvFraming(NvImageFit.contain, viewBox: NvViewBox(double.nan, 0, 0.5, 0.5))),
    contain,
    'non-finite view box frames the whole image',
  );

  // computeScaledDimensions.
  c.eq(computeScaledDimensions(4000, 2000, 512), (512, 256), 'scale landscape');
  c.eq(computeScaledDimensions(2000, 4000, 512), (256, 512), 'scale portrait');
  c.eq(computeScaledDimensions(100, 50, 512), (100, 50), 'no upscale');
  c.eq(computeScaledDimensions(100, 50, 0), (100, 50), 'maxEdge 0');
  c.eq(computeScaledDimensions(10000, 1, 64), (64, 1), 'min 1px floor');

  // resolveSamplingMode.
  c.eq(
    resolveSamplingMode(NvImageSampling.nearest, isExact: false, isMinifying: true),
    NvResolvedSampling.nearest,
    'sampling nearest',
  );
  c.eq(
    resolveSamplingMode(NvImageSampling.auto, isExact: true, isMinifying: false),
    NvResolvedSampling.nearest,
    'sampling auto exact',
  );
  c.eq(
    resolveSamplingMode(NvImageSampling.auto, isExact: false, isMinifying: true),
    NvResolvedSampling.trilinear,
    'sampling auto minifying',
  );
  c.eq(
    resolveSamplingMode(NvImageSampling.auto, isExact: false, isMinifying: false),
    NvResolvedSampling.linear,
    'sampling auto magnifying',
  );
  c.eq(
    resolveSamplingMode(NvImageSampling.high, isExact: false, isMinifying: false),
    NvResolvedSampling.cubic,
    'sampling high magnifying',
  );
}
