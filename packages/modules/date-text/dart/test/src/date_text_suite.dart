import 'package:nve_date_text_dart/nve_date_text_dart.dart';
import 'package:nve_host/nve_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class DateTextCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');
}

String _fmt(int start, int target, int mode, String fallback, int now) => formatDateText(
      startEpochS: BigInt.from(start),
      targetEpochS: BigInt.from(target),
      mode: mode,
      fallback: fallback,
      nowEpochS: BigInt.from(now),
    );

void runDateTextSuite(DateTextCheck c) {
  c.eq(NveDateTextTables.all.length, 1, 'NveDateTextTables.all length');
  c.eq(DateTextTable.key, constId('nve.date_text'), 'DateTextTable.key');
  c.eq(NveDateTextMode.timer, 0, 'timer discriminant');
  c.eq(NveDateTextMode.boundedCountdown, 1, 'boundedCountdown discriminant');
  c.eq(NveDateTextMode.relative, 2, 'relative discriminant');
  c.eq(NveDateTextMode.time, 3, 'time discriminant');
  c.eq(NveDateTextMode.date, 4, 'date discriminant');
  c.eq(NveDateTextMode.offset, 5, 'offset discriminant');

  c.eq(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 900), '1:35', 'bounded before start');
  c.eq(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 1030), '1:05', 'bounded mid');
  c.eq(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 1095), '0:00', 'bounded at target');
  c.eq(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 2000), '0:00', 'bounded past target');
  c.eq(_fmt(0, 0, NveDateTextMode.boundedCountdown, 'Done', 2000), 'Done', 'bounded fallback');

  c.eq(_fmt(1000, 0, NveDateTextMode.timer, '--', 4665), '1:01:05', 'timer elapsed h:mm:ss');
  c.eq(_fmt(0, 1060, NveDateTextMode.timer, '--', 1000), '1:00', 'timer remaining');
  c.eq(_fmt(0, 1060, NveDateTextMode.timer, '--', 1075), '0:15', 'timer abs past target');
  c.eq(_fmt(0, 0, NveDateTextMode.timer, 'Idle', 1000), 'Idle', 'timer fallback');

  c.eq(_fmt(0, 1045, NveDateTextMode.relative, '', 1000), '45s', 'relative seconds');
  c.eq(_fmt(0, 1300, NveDateTextMode.relative, '', 1000), '5m', 'relative minutes');
  c.eq(_fmt(0, 9100, NveDateTextMode.relative, '', 1000), '2h 15m', 'relative hours+mins');
  c.eq(_fmt(0, 1000 + 3 * 86400, NveDateTextMode.relative, '', 1000), '3d', 'relative days');
  c.eq(_fmt(0, 1000, NveDateTextMode.offset, '', 1000), 'now', 'offset now');
  c.eq(_fmt(0, 1300, NveDateTextMode.offset, '', 1000), '+5m', 'offset future');
  c.eq(_fmt(0, 700, NveDateTextMode.offset, '', 1000), '-5m', 'offset past');

  c.eq(_fmt(0, 1709215509, NveDateTextMode.time, '', 0), '14:05', 'utc time');
  c.eq(_fmt(0, 1709215509, NveDateTextMode.date, '', 0), '2024-02-29', 'utc leap date');
  c.eq(formatIso8601Utc(BigInt.from(1709215509)), '2024-02-29T14:05:09Z', 'iso8601 leap');
  c.eq(formatIso8601Utc(BigInt.from(-1)), '1969-12-31T23:59:59Z', 'iso8601 -1');

  final y0 = BigInt.parse('-62167219200');
  c.eq(formatIso8601Utc(y0), '0000-01-01T00:00:00Z', 'year 0');
  c.eq(formatIso8601Utc(y0 - BigInt.one), '-0001-12-31T23:59:59Z', 'year -1');
  c.eq(
    formatDateText(
      startEpochS: BigInt.zero,
      targetEpochS: y0 - BigInt.one,
      mode: NveDateTextMode.date,
      fallback: '',
      nowEpochS: BigInt.zero,
    ),
    '-0001-12-31',
    'date mode year -1',
  );

  final i64Min = const Key64(0x00000000, 0x80000000).toSignedBigInt();
  final i64Max = const Key64(0xFFFFFFFF, 0x7FFFFFFF).toSignedBigInt();
  c.that(formatIso8601Utc(i64Min).endsWith('Z'), 'iso8601 i64Min ends with Z');
  c.that(formatIso8601Utc(i64Max).endsWith('Z'), 'iso8601 i64Max ends with Z');
  c.eq(
    formatDateText(
      startEpochS: i64Min,
      targetEpochS: i64Max,
      mode: NveDateTextMode.boundedCountdown,
      fallback: '',
      nowEpochS: i64Max,
    ),
    '0:00',
    'extreme i64 bounded countdown',
  );
}
