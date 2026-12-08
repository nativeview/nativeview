/// Grid-aligned `f64` stepping math, IEEE-754 `f32` payload codecs, RTL navigation, and typed
/// row reader matching `nativeview-stepper` Rust semantics across VM and Web.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_stepper_tables.generated.dart';

final ByteData _f32Scratch = ByteData(4);

double _toF32(double v) {
  final canonical = v == 0.0 ? 0.0 : v;
  _f32Scratch.setFloat32(0, canonical, Endian.little);
  final out = _f32Scratch.getFloat32(0, Endian.little);
  return out == 0.0 ? 0.0 : out;
}

double _roundHalfAwayFromZero(double x) => x >= 0.0 ? (x + 0.5).floorToDouble() : (x - 0.5).ceilToDouble();

/// Encodes a stepper value into an inline IEEE-754 `f32` `u32` payload word, canonicalizing `-0.0`.
int encodeStepperValue(double v) {
  final canonical = v == 0.0 ? 0.0 : v;
  _f32Scratch.setFloat32(0, canonical, Endian.little);
  return _f32Scratch.getUint32(0, Endian.little);
}

/// Decodes a finite IEEE-754 `f32` stepper value from an inline `u32` payload word, or `null`.
double? decodeStepperValue(int word) {
  _f32Scratch.setUint32(0, word & 0xFFFFFFFF, Endian.little);
  final v = _f32Scratch.getFloat32(0, Endian.little);
  if (!v.isFinite) return null;
  return v == 0.0 ? 0.0 : v;
}

/// Normalizes `(min, max)` into a finite ordered pair `(min, max)` after narrowing to `f32`.
({double min, double max}) normalizeStepperBounds(double min, double max) {
  final lo32 = _toF32(min);
  final hi32 = _toF32(max);
  if (!lo32.isFinite || !hi32.isFinite) return (min: 0.0, max: 0.0);
  return (min: math.min(lo32, hi32), max: math.max(lo32, hi32));
}

/// Normalizes [step] after narrowing to `f32`, falling back to `1.0` for non-finite or non-positive values.
double normalizeStepperStep(double step) {
  final st32 = _toF32(step);
  return (st32.isFinite && st32 > 0.0) ? st32 : 1.0;
}

/// Clamps [value] into normalized `[min, max]` after narrowing to `f32`, mapping non-finite values to `lo`.
double clampStepperValue(double value, double min, double max) {
  final bounds = normalizeStepperBounds(min, max);
  final v32 = _toF32(value);
  if (!v32.isFinite || bounds.max <= bounds.min) return bounds.min;
  final clamped = v32 < bounds.min ? bounds.min : (v32 > bounds.max ? bounds.max : v32);
  return clamped == 0.0 ? 0.0 : clamped;
}

/// Steps [current] by `deltaSteps * normalizeStepperStep(step)` within normalized `[min, max]`.
///
/// Uses grid-aligned `f64` arithmetic relative to `min` so decimal steps like `0.1` reach exact
/// `min`/`max` without floating-point drift or premature wrapping.
double? stepStepperValue(
  double current,
  double min,
  double max,
  double step, {
  bool wraps = false,
  required int deltaSteps,
}) {
  if (deltaSteps == 0) return null;
  final bounds = normalizeStepperBounds(min, max);
  final lo = bounds.min;
  final hi = bounds.max;
  if (hi <= lo) return null;

  final cur = clampStepperValue(current, lo, hi);
  final st = normalizeStepperStep(step);
  final span = hi - lo;
  final eps = math.min(1e-5 * math.max(st, 1e-6), span * 0.25);

  final double target;
  if (span.isFinite && st >= span * 1e-7) {
    final kCur = (cur - lo) / st;
    final kRound = _roundHalfAwayFromZero(kCur);
    if ((kCur - kRound).abs() <= 1e-4) {
      target = lo + (kRound + deltaSteps) * st;
    } else {
      target = cur + deltaSteps * st;
    }
  } else {
    target = cur + deltaSteps * st;
  }

  final atHi = (hi - cur) <= eps;
  final atLo = (cur - lo) <= eps;

  final double next64;
  if (deltaSteps > 0) {
    if (atHi) {
      next64 = wraps ? lo : hi;
    } else if (target >= hi - eps) {
      next64 = hi;
    } else {
      next64 = target.clamp(lo, hi).toDouble();
    }
  } else {
    if (atLo) {
      next64 = wraps ? hi : lo;
    } else if (target <= lo + eps) {
      next64 = lo;
    } else {
      next64 = target.clamp(lo, hi).toDouble();
    }
  }

  final next = _toF32(next64);
  return next == cur ? null : next;
}

/// Returns `true` when decrementing from [current] is currently permitted.
bool canDecrementStepper(
  double current,
  double min,
  double max, {
  bool wraps = false,
  bool disabled = false,
}) {
  if (disabled) return false;
  final bounds = normalizeStepperBounds(min, max);
  if (bounds.max <= bounds.min) return false;
  return wraps || clampStepperValue(current, bounds.min, bounds.max) > bounds.min;
}

/// Returns `true` when incrementing from [current] is currently permitted.
bool canIncrementStepper(
  double current,
  double min,
  double max, {
  bool wraps = false,
  bool disabled = false,
}) {
  if (disabled) return false;
  final bounds = normalizeStepperBounds(min, max);
  if (bounds.max <= bounds.min) return false;
  return wraps || clampStepperValue(current, bounds.min, bounds.max) < bounds.max;
}

/// Resolves RTL-aware keyboard navigation (`ArrowUp`, `ArrowDown`, `ArrowLeft`, `ArrowRight`,
/// `Home`, `End`) to the next stepper value, or `null` when unhandled or unchanged.
double? resolveStepperNavKey(
  String key,
  double current,
  double min,
  double max,
  double step, {
  bool wraps = false,
  bool isRtl = false,
}) {
  switch (key) {
    case 'ArrowUp':
      return stepStepperValue(current, min, max, step, wraps: wraps, deltaSteps: 1);
    case 'ArrowDown':
      return stepStepperValue(current, min, max, step, wraps: wraps, deltaSteps: -1);
    case 'ArrowRight':
      return stepStepperValue(current, min, max, step, wraps: wraps, deltaSteps: isRtl ? -1 : 1);
    case 'ArrowLeft':
      return stepStepperValue(current, min, max, step, wraps: wraps, deltaSteps: isRtl ? 1 : -1);
    case 'Home':
      final b = normalizeStepperBounds(min, max);
      if (b.max <= b.min) return null;
      final cur = clampStepperValue(current, b.min, b.max);
      return b.min != cur ? b.min : null;
    case 'End':
      final b = normalizeStepperBounds(min, max);
      if (b.max <= b.min) return null;
      final cur = clampStepperValue(current, b.min, b.max);
      return b.max != cur ? b.max : null;
    default:
      return null;
  }
}

/// Decoded `nv.stepper` table row.
final class NvStepperRow {
  const NvStepperRow({
    required this.value,
    required this.min,
    required this.max,
    required this.step,
    required this.wraps,
    required this.disabled,
    required this.label,
    required this.tintRgba,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final bool wraps;
  final bool disabled;
  final String label;
  final int? tintRgba;
}

/// Reads an `nv.stepper` row from [scene] and [table] at [row].
NvStepperRow readStepperRow(SceneReader scene, TableReader table, int row) {
  return NvStepperRow(
    value: table.f32(row, StepperTable.value),
    min: table.f32(row, StepperTable.min),
    max: table.f32(row, StepperTable.max),
    step: table.f32(row, StepperTable.step),
    wraps: table.boolean(row, StepperTable.wraps),
    disabled: table.boolean(row, StepperTable.disabled),
    label: scene.str(table, row, StepperTable.label),
    tintRgba: table.optColor(row, StepperTable.tint)?.packed,
  );
}
