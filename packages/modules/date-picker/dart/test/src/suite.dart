import 'package:nativeview_date_picker_dart/nativeview_date_picker_dart.dart';

final class DatePickerCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void eq<T>(T actual, T expected, String label) {
    if (actual == expected) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected $expected, got $actual');
    }
  }

  void ok(bool cond, String label) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add('$label: expected true');
    }
  }
}

void runDatePickerSuite(DatePickerCheck c) {
  // Generated table + policy sanity.
  c.eq(DatePickerTable.words, 11, 'DatePickerTable.words');
  c.eq(DatePickerTable.eventChange, 0, 'DatePickerTable.eventChange');
  c.ok(nvDatePickerDefaultWidth == 160.0, 'defaultWidth');
  c.ok(nvDatePickerDefaultHeight == 36.0, 'defaultHeight');
  c.ok(nvDatePickerMinWidth == 100.0, 'minWidth');
  c.ok(nvDatePickerCornerRadius == 6.0, 'cornerRadius');
  c.ok(nvDatePickerPaddingX == 10.0, 'paddingX');
  c.ok(nvDatePickerIconSize == 16.0, 'iconSize');
  c.eq(nvDatePickerDisabledOpacity, 0.5, 'disabledOpacity');
  c.eq(nvDatePickerDefaultBgRgba, NvDatePickerPolicy.datePickerBgRgba, 'bgRgba');
  c.eq(nvDatePickerDefaultBorderRgba, NvDatePickerPolicy.datePickerBorderRgba, 'borderRgba');
  c.eq(nvDatePickerDefaultTextRgba, NvDatePickerPolicy.datePickerTextRgba, 'textRgba');
  c.eq(nvDatePickerDefaultPlaceholderRgba, NvDatePickerPolicy.datePickerPlaceholderRgba, 'placeholderRgba');
  c.eq(nvDatePickerDefaultTintRgba, NvDatePickerPolicy.datePickerTintRgba, 'tintRgba');

  // Calendar math & leap years.
  c.ok(isLeapYear(2000), '2000 leap');
  c.ok(isLeapYear(2024), '2024 leap');
  c.ok(!isLeapYear(1900), '1900 not leap');
  c.ok(!isLeapYear(2100), '2100 not leap');
  c.ok(!isLeapYear(2026), '2026 not leap');
  c.eq(daysInMonth(2024, 2), 29, 'feb 2024');
  c.eq(daysInMonth(2100, 2), 28, 'feb 2100');
  c.eq(daysInMonth(2026, 2), 28, 'feb 2026');
  c.eq(daysInMonth(2026, 13), 0, 'month 13');

  // Pack / unpack.
  c.eq(packDate(2024, 2, 29), 20240229, 'pack leap');
  c.eq(packDate(2100, 2, 29), null, 'pack 2100 non-leap');
  c.eq(packDate(2026, 2, 29), null, 'pack non-leap');
  c.eq(unpackDate(0), null, 'unpack 0');
  c.eq(unpackDate(20260230), null, 'unpack feb 30');
  final u = unpackDate(20261207);
  c.eq(u, (year: 2026, month: 12, day: 7), 'unpack valid');

  // Bounds & clamping.
  c.eq(normalizeDateBounds(20261231, 20260101), (min: 20260101, max: 20261231), 'swap bounds');
  c.eq(normalizeDateBounds(20260230, 20261231), (min: nvDateNone, max: 20261231), 'invalid min');
  c.eq(clampDate(20250601, 20260101, 20261231), 20260101, 'clamp min');
  c.eq(clampDate(20270601, 20260101, 20261231), 20261231, 'clamp max');
  c.eq(clampDate(nvDateNone, 20260101, 20261231), nvDateNone, 'clamp none');

  // Day/month arithmetic & year 1 / 9999 overflow boundaries.
  c.eq(addDaysPacked(20240228, 1), 20240229, 'add day leap');
  c.eq(addDaysPacked(20240229, 1), 20240301, 'add day after leap');
  c.eq(addDaysPacked(20260101, -1), 20251231, 'sub day year wrap');
  c.eq(addMonthsPacked(20240131, 1), 20240229, 'add month clamp leap');
  c.eq(addMonthsPacked(20260131, 1), 20260228, 'add month clamp non-leap');
  c.eq(addDaysPacked(10101, -1), null, 'sub day underflow year 1');
  c.eq(addMonthsPacked(10115, -1), null, 'sub month underflow year 1');
  c.eq(addDaysPacked(99991231, 1), null, 'add day overflow year 9999');
  c.eq(addMonthsPacked(99991215, 1), null, 'add month overflow year 9999');

  // ISO-8601 & payload codecs.
  c.eq(formatIsoDate(20261207), '2026-12-07', 'format iso');
  c.eq(formatIsoDate(50304), '0005-03-04', 'format padded year');
  c.eq(formatIsoDate(nvDateNone), null, 'format none');
  c.eq(parseIsoDate('2026-12-07'), 20261207, 'parse iso');
  c.eq(parseIsoDate('2026-02-29'), null, 'parse invalid leap');
  c.eq(parseIsoDate('2026/12/07'), null, 'parse wrong sep');
  c.eq(encodeDatePayload(20261207), 20261207, 'encode valid');
  c.eq(encodeDatePayload(20260230), 0, 'encode invalid');
  c.eq(decodeDatePayload(0), nvDateNone, 'decode 0');
  c.eq(decodeDatePayload(20261207), 20261207, 'decode valid');
  c.eq(decodeDatePayload(20260230), null, 'decode invalid');
  c.eq(decodeDatePayload(0xFFFFFFFF), null, 'decode max u32 invalid');

  // UTC DateTime roundtrip.
  final dt = dateToUtcDateTime(20261207);
  c.ok(dt != null && dt.isUtc, 'utc DateTime');
  c.eq(dateFromDateTime(dt!), 20261207, 'from DateTime');

  // Style resolution.
  final defStyle = resolveDatePickerStyle();
  c.eq(defStyle.radius, nvDatePickerCornerRadius, 'default radius');
  final zeroRad = resolveDatePickerStyle(explicitZeroRadius: true, disabled: true);
  c.eq(zeroRad.radius, 0.0, 'explicit zero radius');
  c.eq(zeroRad.opacity, nvDatePickerDisabledOpacity, 'disabled opacity');
  final darkScheme = resolveDatePickerStyle(dark: true);
  c.eq(darkScheme.bgRgba, nvDatePickerDarkBgRgba, 'dark scheme default background');
  c.eq(darkScheme.borderRgba, nvDatePickerDarkBorderRgba, 'dark scheme default border');
  c.eq(darkScheme.textRgba, nvDatePickerDarkTextRgba, 'dark scheme default text');
  c.eq(darkScheme.iconRgba, nvDatePickerDarkTextRgba, 'dark scheme untinted calendar icon matches light text');
  final lightOnDark = resolveDatePickerStyle(
    visBackgroundRgba: nvDatePickerDarkBgRgba,
    explicitTextRgba: 0xFFF9F5F1,
  );
  c.eq(lightOnDark.bgRgba, nvDatePickerDarkBgRgba, 'explicit dark background preserved');
  c.eq(lightOnDark.iconRgba, 0xFFF9F5F1, 'calendar icon inherits explicit light text on dark surface');
  final tintedDark = resolveDatePickerStyle(
    visBackgroundRgba: nvDatePickerDarkBgRgba,
    explicitTextRgba: 0xFFF9F5F1,
    tintRgba: 0xFFEB6325,
  );
  c.eq(tintedDark.iconRgba, 0xFFEB6325, 'explicit tint overrides text color for calendar icon');
}
