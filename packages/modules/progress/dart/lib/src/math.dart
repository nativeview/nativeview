/// Deterministic progress fraction evaluation matching `nativeview-progress` Rust spec (web-safe 64-bit).
library;

import 'nv_progress_policy.generated.dart';

/// Default standalone linear progress bar width in logical pixels (from `PROGRESS_POLICY`).
const int progressDefaultWidthPx = NvProgressPolicy.progressDefaultWidthPx;

/// Default standalone linear progress bar height in logical pixels (from `PROGRESS_POLICY`).
const int progressDefaultHeightPx = NvProgressPolicy.progressDefaultHeightPx;

/// Computes the resolved progress fraction in `[0.0, 1.0]` at [nowEpochS], or `null` when
/// [indeterminate] is `true`.
///
/// Matches `nativeview_progress::Progress::compute_fraction`:
/// 1. `indeterminate == true` returns `null`.
/// 2. `timerEndS > timerStartS` interpolates `(now - start) / (end - start)` clamped to `[0.0, 1.0]`.
/// 3. Otherwise computes `value / total` clamped to `[0.0, 1.0]` (`0.0` on non-finite or `total <= 0`).
/// 4. When `countsDown == true` on a valid range, returns `1.0 - frac`.
double? computeProgressFraction({
  required double value,
  required double total,
  required bool indeterminate,
  required bool countsDown,
  required BigInt timerStartS,
  required BigInt timerEndS,
  required BigInt nowEpochS,
}) {
  if (indeterminate) {
    return null;
  }
  final double frac;
  if (timerEndS > timerStartS) {
    final span = timerEndS - timerStartS;
    var elapsed = nowEpochS - timerStartS;
    if (elapsed < BigInt.zero) {
      elapsed = BigInt.zero;
    } else if (elapsed > span) {
      elapsed = span;
    }
    frac = (elapsed.toDouble() / span.toDouble()).clamp(0.0, 1.0);
  } else {
    if (!value.isFinite || !total.isFinite || total <= 0.0) {
      return 0.0;
    }
    final ratio = value / total;
    if (!ratio.isFinite) {
      return 0.0;
    }
    frac = ratio.clamp(0.0, 1.0);
  }
  final resolved = countsDown ? 1.0 - frac : frac;
  return resolved == 0.0 ? 0.0 : resolved;
}
