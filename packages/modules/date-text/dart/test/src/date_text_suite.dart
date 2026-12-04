import 'package:nativeview_date_text_dart/nativeview_date_text_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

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
  c.eq(NvDateTextTables.all.length, 1, 'NvDateTextTables.all length');
  c.eq(DateTextTable.key, constId('nv.date_text'), 'DateTextTable.key');
  c.eq(NvDateTextMode.timer, 0, 'timer discriminant');
  c.eq(NvDateTextMode.boundedCountdown, 1, 'boundedCountdown discriminant');
  c.eq(NvDateTextMode.relative, 2, 'relative discriminant');
  c.eq(NvDateTextMode.time, 3, 'time discriminant');
  c.eq(NvDateTextMode.date, 4, 'date discriminant');
  c.eq(NvDateTextMode.offset, 5, 'offset discriminant');

  c.eq(_fmt(1000, 1095, NvDateTextMode.boundedCountdown, '--', 900), '1:35', 'bounded before start');
  c.eq(_fmt(1000, 1095, NvDateTextMode.boundedCountdown, '--', 1030), '1:05', 'bounded mid');
  c.eq(_fmt(1000, 1095, NvDateTextMode.boundedCountdown, '--', 1095), '0:00', 'bounded at target');
  c.eq(_fmt(1000, 1095, NvDateTextMode.boundedCountdown, '--', 2000), '0:00', 'bounded past target');
  c.eq(_fmt(0, 0, NvDateTextMode.boundedCountdown, 'Done', 2000), 'Done', 'bounded fallback');

  c.eq(_fmt(1000, 0, NvDateTextMode.timer, '--', 4665), '1:01:05', 'timer elapsed h:mm:ss');
  c.eq(_fmt(0, 1060, NvDateTextMode.timer, '--', 1000), '1:00', 'timer remaining');
  c.eq(_fmt(0, 1060, NvDateTextMode.timer, '--', 1075), '0:15', 'timer abs past target');
  c.eq(_fmt(0, 0, NvDateTextMode.timer, 'Idle', 1000), 'Idle', 'timer fallback');

  c.eq(_fmt(0, 1045, NvDateTextMode.relative, '', 1000), '45s', 'relative seconds');
  c.eq(_fmt(0, 1300, NvDateTextMode.relative, '', 1000), '5m', 'relative minutes');
  c.eq(_fmt(0, 9100, NvDateTextMode.relative, '', 1000), '2h 15m', 'relative hours+mins');
  c.eq(_fmt(0, 1000 + 3 * 86400, NvDateTextMode.relative, '', 1000), '3d', 'relative days');
  c.eq(_fmt(0, 1000, NvDateTextMode.offset, '', 1000), 'now', 'offset now');
  c.eq(_fmt(0, 1300, NvDateTextMode.offset, '', 1000), '+5m', 'offset future');
  c.eq(_fmt(0, 700, NvDateTextMode.offset, '', 1000), '-5m', 'offset past');

  c.eq(_fmt(0, 1709215509, NvDateTextMode.time, '', 0), '14:05', 'utc time');
  c.eq(_fmt(0, 1709215509, NvDateTextMode.date, '', 0), '2024-02-29', 'utc leap date');
  c.eq(formatIso8601Utc(BigInt.from(1709215509)), '2024-02-29T14:05:09Z', 'iso8601 leap');
  c.eq(formatIso8601Utc(BigInt.from(-1)), '1969-12-31T23:59:59Z', 'iso8601 -1');

  final y0 = BigInt.parse('-62167219200');
  c.eq(formatIso8601Utc(y0), '0000-01-01T00:00:00Z', 'year 0');
  c.eq(formatIso8601Utc(y0 - BigInt.one), '-0001-12-31T23:59:59Z', 'year -1');
  c.eq(
    formatDateText(
      startEpochS: BigInt.zero,
      targetEpochS: y0 - BigInt.one,
      mode: NvDateTextMode.date,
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
      mode: NvDateTextMode.boundedCountdown,
      fallback: '',
      nowEpochS: i64Max,
    ),
    '0:00',
    'extreme i64 bounded countdown',
  );
}
