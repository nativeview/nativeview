/// Pure-Dart gauge fraction normalization and style predicates matching `nve-gauge` Rust spec.
library;

import 'nve_gauge_tables.generated.dart';

/// Normalizes [value] within `[min, max]` into `[0.0, 1.0]`, returning `0.0` on non-finite inputs
/// or degenerate bounds (`max <= min`).
double normalizeGaugeFraction(double value, double min, double max) {
  if (!value.isFinite || !min.isFinite || !max.isFinite || max <= min) {
    return 0.0;
  }
  final span = max - min;
  if (!span.isFinite || span <= 0.0) {
    return 0.0;
  }
  final ratio = (value - min) / span;
  if (!ratio.isFinite) {
    return 0.0;
  }
  final clamped = ratio.clamp(0.0, 1.0);
  return clamped == 0.0 ? 0.0 : clamped;
}

/// Returns `true` for circular [NveGaugeStyle] variants (`circular`, `circularCapacity`).
bool isCircularGaugeStyle(int style) =>
    style == NveGaugeStyle.circular || style == NveGaugeStyle.circularCapacity;

/// Returns `true` for capacity [NveGaugeStyle] variants (`circularCapacity`, `linearCapacity`).
bool isCapacityGaugeStyle(int style) =>
    style == NveGaugeStyle.circularCapacity || style == NveGaugeStyle.linearCapacity;
