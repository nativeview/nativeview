/// Wall-clock seconds helpers, 12h/24h display & ISO-8601 formatting/parsing, event payload
/// codecs, and typed row reader matching `nativeview-time-picker` Rust semantics across VM and Web.
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'nv_time_picker_tables.generated.dart';

/// Sentinel value indicating no time is selected (`-1`).
const int nvTimeNone = -1;

/// Maximum valid wall-clock time in seconds since midnight (`23:59:59` = `86399`).
const int nvMaxTimeSeconds = 86399;

/// Default step interval in seconds (`60` = 1 minute).
const int nvDefaultStepSeconds = 60;

/// Inline payload word representing [nvTimeNone] (`0xFFFFFFFF`, keeping `0` valid for `00:00:00`).
const int nvTimePayloadNone = 0xFFFFFFFF;

/// Normalizes [stepSeconds], replacing `0` (or negative values) with [nvDefaultStepSeconds] (`60`).
int normalizeStepSeconds(int stepSeconds) {
  final u = stepSeconds & 0xFFFFFFFF;
  return u == 0 ? nvDefaultStepSeconds : u;
}

/// Returns `true` when [stepSeconds] implies seconds-level granularity (`normalized % 60 != 0`).
bool showsSeconds(int stepSeconds) => normalizeStepSeconds(stepSeconds) % 60 != 0;

/// Packs validated `(hour, minute, second)` into seconds since midnight (`0..=86399`), or `null`.
int? packTime(int hour, int minute, int second) {
  if (hour < 0 || hour >= 24 || minute < 0 || minute >= 60 || second < 0 || second >= 60) {
    return null;
  }
  return hour * 3600 + minute * 60 + second;
}

/// Unpacks seconds since midnight (`0..=86399`) into `(hour, minute, second)`, or `null`.
({int hour, int minute, int second})? unpackTime(int secs) {
  if (secs < 0 || secs > nvMaxTimeSeconds) return null;
  return (hour: secs ~/ 3600, minute: (secs % 3600) ~/ 60, second: secs % 60);
}

/// Normalizes `(min, max)` into valid ordered bounds `(min, max)` (`-1` = unbounded).
({int min, int max}) normalizeTimeBounds(int min, int max) {
  final lo = unpackTime(min) != null ? min : nvTimeNone;
  final hi = unpackTime(max) != null ? max : nvTimeNone;
  if (lo != nvTimeNone && hi != nvTimeNone && lo > hi) {
    return (min: hi, max: lo);
  }
  return (min: lo, max: hi);
}

/// Clamps [secs] into normalized `[min, max]`, returning [nvTimeNone] if unset or invalid.
int clampTime(int secs, int min, int max) {
  if (unpackTime(secs) == null) return nvTimeNone;
  final bounds = normalizeTimeBounds(min, max);
  var out = secs;
  if (bounds.min != nvTimeNone && out < bounds.min) out = bounds.min;
  if (bounds.max != nvTimeNone && out > bounds.max) out = bounds.max;
  return out;
}

/// Steps [current] by `deltaSteps * normalizeStepSeconds(stepSeconds)` within normalized bounds.
int? stepTimeSeconds(int current, int min, int max, int stepSeconds, int deltaSteps) {
  if (deltaSteps == 0) return null;
  final bounds = normalizeTimeBounds(min, max);
  final effLo = bounds.min != nvTimeNone ? bounds.min : 0;
  final effHi = bounds.max != nvTimeNone ? bounds.max : nvMaxTimeSeconds;
  if (unpackTime(current) == null) {
    final seed = bounds.min != nvTimeNone ? bounds.min : (bounds.max != nvTimeNone ? bounds.max : 0);
    return clampTime(seed, bounds.min, bounds.max);
  }
  final step = normalizeStepSeconds(stepSeconds);
  final base = clampTime(current, bounds.min, bounds.max);
  final int clamped;
  if (deltaSteps > 0) {
    final room = effHi - base;
    clamped = (step > room || deltaSteps > room ~/ step) ? effHi : base + deltaSteps * step;
  } else {
    final room = base - effLo;
    final mag = -deltaSteps;
    clamped = (step > room || mag > room ~/ step) ? effLo : base - mag * step;
  }
  return clamped == current ? null : clamped;
}

/// Formats valid seconds since midnight as ISO-8601 `"HH:MM"` or `"HH:MM:SS"`, or `null`.
String? formatIsoTime(int secs, {bool includeSeconds = false}) {
  final hms = unpackTime(secs);
  if (hms == null) return null;
  final h = hms.hour.toString().padLeft(2, '0');
  final m = hms.minute.toString().padLeft(2, '0');
  if (!includeSeconds) return '$h:$m';
  final s = hms.second.toString().padLeft(2, '0');
  return '$h:$m:$s';
}

/// Formats valid seconds since midnight in 24-hour (`"HH:MM"` / `"HH:MM:SS"`) or 12-hour
/// (`"H:MM AM"` / `"HH:MM:SS PM"`) display form, or `null` if unset/invalid.
String? formatDisplayTime(int secs, {required bool use24h, bool includeSeconds = false}) {
  final hms = unpackTime(secs);
  if (hms == null) return null;
  final m = hms.minute.toString().padLeft(2, '0');
  final secSuffix = includeSeconds ? ':${hms.second.toString().padLeft(2, '0')}' : '';
  if (use24h) {
    final h = hms.hour.toString().padLeft(2, '0');
    return '$h:$m$secSuffix';
  }
  final h12 = (hms.hour % 12 == 0) ? 12 : (hms.hour % 12);
  final suffix = hms.hour >= 12 ? 'PM' : 'AM';
  return '$h12:$m$secSuffix $suffix';
}

/// Parses a strict ISO-8601 `"HH:MM"` or `"HH:MM:SS"` string into seconds since midnight, or `null`.
int? parseIsoTime(String s) {
  if ((s.length != 5 && s.length != 8) || s.codeUnitAt(2) != 0x3A) return null;
  int? d(int idx) {
    final c = s.codeUnitAt(idx);
    return (c >= 0x30 && c <= 0x39) ? c - 0x30 : null;
  }

  final h0 = d(0), h1 = d(1), m0 = d(3), m1 = d(4);
  if (h0 == null || h1 == null || m0 == null || m1 == null) return null;
  var sec = 0;
  if (s.length == 8) {
    if (s.codeUnitAt(5) != 0x3A) return null;
    final s0 = d(6), s1 = d(7);
    if (s0 == null || s1 == null) return null;
    sec = s0 * 10 + s1;
  }
  return packTime(h0 * 10 + h1, m0 * 10 + m1, sec);
}

/// Encodes seconds since midnight into an inline `u32` `payload[0]` word.
int encodeTimePayload(int secs) => unpackTime(secs) != null ? secs : nvTimePayloadNone;

/// Decodes an inline `u32` `payload[0]` word into [nvTimeNone] (cleared), valid seconds, or `null`.
int? decodeTimePayload(int word) {
  final u = word & 0xFFFFFFFF;
  if (u == nvTimePayloadNone) return nvTimeNone;
  return u <= nvMaxTimeSeconds ? u : null;
}

/// Decoded `nv.time_picker` table row.
final class NvTimePickerRow {
  const NvTimePickerRow({
    required this.value,
    required this.min,
    required this.max,
    required this.stepSeconds,
    required this.use24h,
    required this.disabled,
    required this.placeholder,
    required this.label,
    required this.tintRgba,
  });

  final int value;
  final int min;
  final int max;
  final int stepSeconds;
  final bool use24h;
  final bool disabled;
  final String placeholder;
  final String label;
  final int? tintRgba;

  bool get includeSeconds => showsSeconds(stepSeconds);
  String? get formattedDisplay =>
      formatDisplayTime(value, use24h: use24h, includeSeconds: includeSeconds);
}

/// Reads an `nv.time_picker` row from [scene] and [table] at [row].
NvTimePickerRow readTimePickerRow(SceneReader scene, TableReader table, int row) {
  return NvTimePickerRow(
    value: table.i32(row, TimePickerTable.value),
    min: table.i32(row, TimePickerTable.min),
    max: table.i32(row, TimePickerTable.max),
    stepSeconds: table.u32(row, TimePickerTable.stepSeconds),
    use24h: table.boolean(row, TimePickerTable.use24h),
    disabled: table.boolean(row, TimePickerTable.disabled),
    placeholder: scene.str(table, row, TimePickerTable.placeholder),
    label: scene.str(table, row, TimePickerTable.label),
    tintRgba: table.optColor(row, TimePickerTable.tint)?.packed,
  );
}
