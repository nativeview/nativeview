/// Deterministic progress fraction evaluation matching `nve-progress` Rust spec (web-safe 64-bit).
library;

import 'package:nve_host/nve_host.dart' show Key64;

final BigInt _two64 = BigInt.one << 64;

/// Decodes a two's-complement signed 64-bit `(lo, hi)` [Key64] into an exact [BigInt].
BigInt signedI64BigInt(Key64 bits) {
  final unsigned = (BigInt.from(bits.hi & 0xFFFFFFFF) << 32) | BigInt.from(bits.lo & 0xFFFFFFFF);
  return (bits.hi & 0x80000000) != 0 ? unsigned - _two64 : unsigned;
}

/// Computes the resolved progress fraction in `[0.0, 1.0]` at [nowEpochS], or `null` when
/// [indeterminate] is `true`.
///
/// Matches `nve_progress::Progress::compute_fraction`:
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
