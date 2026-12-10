/// Single-source Dart splash exit, metrics, and image-width validation matching
/// `nativeview_splash::contract` and [NvSplashPolicy].
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_splash_policy.generated.dart';
import 'splash_hybrid_types.generated.dart';

/// Default splash icon/logo width in density-independent pixels (`dp`).
int get defaultSplashImageWidthDp => NvSplashPolicy.defaultImageWidthDp;

/// Default splash exit transition duration in milliseconds.
int get defaultSplashExitDurationMs => NvSplashPolicy.defaultExitDurationMs;

/// Default `ScaleFade` exit target scale factor multiplied by 1000.
int get defaultSplashExitScaleX1000 => NvSplashPolicy.defaultExitScaleX1000;

/// Returns `true` iff `widthDp` lies within `[NvSplashPolicy.minImageWidthDp, NvSplashPolicy.maxImageWidthDp]`.
bool isValidSplashImageWidthDp(int widthDp) =>
    widthDp >= NvSplashPolicy.minImageWidthDp &&
    widthDp <= NvSplashPolicy.maxImageWidthDp;

/// Validates `exit` against [NvSplashPolicy], throwing [DirectException] on invalid parameters.
void validateSplashExit(SplashExit exit) {
  if (exit.durationMs < 0 || exit.durationMs > NvSplashPolicy.maxExitDurationMs) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'splash exit duration out of range',
    );
  }
  switch (exit.kind) {
    case SplashExitKind.instant:
      if (exit.durationMs != 0) {
        throw DirectException(
          ModStatus.invalidArg.code,
          'instant splash exit requires durationMs == 0',
        );
      }
    case SplashExitKind.fade:
      break;
    case SplashExitKind.scaleFade:
      if (exit.scaleX1000 < NvSplashPolicy.minExitScaleX1000 ||
          exit.scaleX1000 > NvSplashPolicy.maxExitScaleX1000) {
        throw DirectException(
          ModStatus.invalidArg.code,
          'scaleFade scaleX1000 out of range',
        );
      }
  }
}

/// Validates [SplashMetrics] geometry fields (finite and non-negative dimensions).
void validateSplashMetrics(SplashMetrics metrics) {
  final values = <double>[
    metrics.iconX,
    metrics.iconY,
    metrics.iconWidth,
    metrics.iconHeight,
    metrics.viewportWidth,
    metrics.viewportHeight,
  ];
  if (values.any((v) => !v.isFinite)) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'splash metrics contain non-finite coordinates',
    );
  }
  if (metrics.iconWidth < 0 ||
      metrics.iconHeight < 0 ||
      metrics.viewportWidth < 0 ||
      metrics.viewportHeight < 0) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'splash metrics contain negative dimensions',
    );
  }
}
