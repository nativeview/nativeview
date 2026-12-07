/// Packed `YYYYMMDD` civil date helpers, ISO-8601 codec, and event payload codecs matching
/// `nativeview-date-picker` Rust semantics across VM and Web.
library;

/// Packed civil date sentinel meaning unset / no date selected (`0`).
const int nvDateNone = 0;

/// Minimum supported Gregorian civil year (`1`).
const int nvDateMinYear = 1;

/// Maximum supported Gregorian civil year (`9999`).
const int nvDateMaxYear = 9999;

/// Returns `true` when Gregorian [year] is a leap year.
bool isLeapYear(int year) => (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);

/// Returns days in `(year, month)` (`1..12`), or `0` when [month] is out of range.
int daysInMonth(int year, int month) => switch (month) {
      1 || 3 || 5 || 7 || 8 || 10 || 12 => 31,
      4 || 6 || 9 || 11 => 30,
      2 => isLeapYear(year) ? 29 : 28,
      _ => 0,
    };

/// Packs a validated Gregorian civil date `(year, month, day)` into `YYYYMMDD`, or `null` if invalid.
int? packDate(int year, int month, int day) {
  if (year < nvDateMinYear || year > nvDateMaxYear || month < 1 || month > 12) {
    return null;
  }
  final dim = daysInMonth(year, month);
  if (day < 1 || day > dim) {
    return null;
  }
  return year * 10000 + month * 100 + day;
}

/// Unpacks a validated `YYYYMMDD` integer into `(year, month, day)`, or `null` if unset/invalid.
({int year, int month, int day})? unpackDate(int packed) {
  if (packed <= 0) return null;
  final year = packed ~/ 10000;
  final month = (packed ~/ 100) % 100;
  final day = packed % 100;
  if (packDate(year, month, day) != packed) return null;
  return (year: year, month: month, day: day);
}

/// Normalizes `(min, max)` into valid ordered bounds `(min, max)` (`0` = unbounded), swapping
/// inverted bounds and clearing invalid non-zero inputs.
({int min, int max}) normalizeDateBounds(int min, int max) {
  final lo = unpackDate(min) != null ? min : nvDateNone;
  final hi = unpackDate(max) != null ? max : nvDateNone;
  if (lo != nvDateNone && hi != nvDateNone && lo > hi) {
    return (min: hi, max: lo);
  }
  return (min: lo, max: hi);
}

/// Clamps [val] into normalized `[min, max]`, returning [nvDateNone] if [val] is unset or invalid.
int clampDate(int val, int min, int max) {
  if (unpackDate(val) == null) return nvDateNone;
  final bounds = normalizeDateBounds(min, max);
  var out = val;
  if (bounds.min != nvDateNone && out < bounds.min) out = bounds.min;
  if (bounds.max != nvDateNone && out > bounds.max) out = bounds.max;
  return out;
}

int _divEuclid(int a, int b) {
  final q = a ~/ b;
  final r = a.remainder(b);
  return r < 0 ? q - 1 : q;
}

int _remEuclid(int a, int b) {
  final r = a.remainder(b);
  return r < 0 ? r + b : r;
}

/// Converts a Gregorian civil date `(year, month, day)` to signed days since `1970-01-01`.
int daysFromCivil(int year, int month, int day) {
  final y = year - (month <= 2 ? 1 : 0);
  final era = _divEuclid(y, 400);
  final yoe = _remEuclid(y, 400);
  final doy = (153 * (month > 2 ? month - 3 : month + 9) + 2) ~/ 5 + day - 1;
  final doe = yoe * 365 + yoe ~/ 4 - yoe ~/ 100 + doy;
  return era * 146097 + doe - 719468;
}

/// Converts signed days since `1970-01-01` to Gregorian `(year, month, day)`.
({int year, int month, int day}) civilFromDays(int days) {
  final z = days + 719468;
  final era = _divEuclid(z, 146097);
  final doe = _remEuclid(z, 146097);
  final yoe = (doe - doe ~/ 1460 + doe ~/ 36524 - doe ~/ 146096) ~/ 365;
  final y = yoe + era * 400;
  final doy = doe - (365 * yoe + yoe ~/ 4 - yoe ~/ 100);
  final mp = (5 * doy + 2) ~/ 153;
  final d = doy - (153 * mp + 2) ~/ 5 + 1;
  final m = mp < 10 ? mp + 3 : mp - 9;
  final year = y + (m <= 2 ? 1 : 0);
  return (year: year, month: m, day: d);
}

/// Shifts a valid packed `YYYYMMDD` date by [delta] days, returning `null` if invalid or out of range.
int? addDaysPacked(int packed, int delta) {
  final ymd = unpackDate(packed);
  if (ymd == null) return null;
  final c = civilFromDays(daysFromCivil(ymd.year, ymd.month, ymd.day) + delta);
  return packDate(c.year, c.month, c.day);
}

/// Shifts a valid packed `YYYYMMDD` date by [delta] months (clamping day to target month length).
int? addMonthsPacked(int packed, int delta) {
  final ymd = unpackDate(packed);
  if (ymd == null) return null;
  final totalMonths = ymd.year * 12 + (ymd.month - 1) + delta;
  final ny = _divEuclid(totalMonths, 12);
  final nm = _remEuclid(totalMonths, 12) + 1;
  if (ny < nvDateMinYear || ny > nvDateMaxYear) return null;
  final dim = daysInMonth(ny, nm);
  final nd = ymd.day > dim ? dim : ymd.day;
  return packDate(ny, nm, nd);
}

/// Formats a valid packed `YYYYMMDD` date as ISO-8601 `"YYYY-MM-DD"`, or `null` when unset/invalid.
String? formatIsoDate(int packed) {
  final ymd = unpackDate(packed);
  if (ymd == null) return null;
  final y = ymd.year.toString().padLeft(4, '0');
  final m = ymd.month.toString().padLeft(2, '0');
  final d = ymd.day.toString().padLeft(2, '0');
  return '$y-$m-$d';
}

/// Parses a strict ISO-8601 `"YYYY-MM-DD"` string into a validated packed `YYYYMMDD`, or `null`.
int? parseIsoDate(String s) {
  if (s.length != 10 || s.codeUnitAt(4) != 0x2D || s.codeUnitAt(7) != 0x2D) {
    return null;
  }
  int? d(int idx) {
    final c = s.codeUnitAt(idx);
    return (c >= 0x30 && c <= 0x39) ? c - 0x30 : null;
  }

  final y0 = d(0), y1 = d(1), y2 = d(2), y3 = d(3);
  final m0 = d(5), m1 = d(6), d0 = d(8), d1 = d(9);
  if (y0 == null ||
      y1 == null ||
      y2 == null ||
      y3 == null ||
      m0 == null ||
      m1 == null ||
      d0 == null ||
      d1 == null) {
    return null;
  }
  return packDate(y0 * 1000 + y1 * 100 + y2 * 10 + y3, m0 * 10 + m1, d0 * 10 + d1);
}

/// Encodes a packed date into a `u32` `payload[0]` word (`0` for unset/invalid).
int encodeDatePayload(int packed) => unpackDate(packed) != null ? packed : nvDateNone;

/// Decodes a `u32` `payload[0]` word into `0` (cleared), valid `YYYYMMDD`, or `null` if corrupt.
int? decodeDatePayload(int word) {
  final u = word & 0xFFFFFFFF;
  if (u == 0) return nvDateNone;
  if (u > 0x7FFFFFFF) return null;
  return unpackDate(u) != null ? u : null;
}

/// Converts a valid packed `YYYYMMDD` date into a UTC [DateTime], or `null` when unset/invalid.
DateTime? dateToUtcDateTime(int packed) {
  final ymd = unpackDate(packed);
  if (ymd == null) return null;
  return DateTime.utc(ymd.year, ymd.month, ymd.day);
}

/// Extracts a packed `YYYYMMDD` date from [dt]'s civil `(year, month, day)` fields.
int? dateFromDateTime(DateTime dt) => packDate(dt.year, dt.month, dt.day);
