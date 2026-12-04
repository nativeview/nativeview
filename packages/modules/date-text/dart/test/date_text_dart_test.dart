import 'package:nve_date_text_dart/nve_date_text_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:test/test.dart';

String _fmt(int start, int target, int mode, String fallback, int now) => formatDateText(
      startEpochS: BigInt.from(start),
      targetEpochS: BigInt.from(target),
      mode: mode,
      fallback: fallback,
      nowEpochS: BigInt.from(now),
    );

void main() {
  test('DateTextTable mirror and mode discriminants match Rust spec', () {
    expect(NveDateTextTables.all, hasLength(1));
    expect(DateTextTable.key, constId('nve.date_text'));
    expect(NveDateTextMode.timer, 0);
    expect(NveDateTextMode.boundedCountdown, 1);
    expect(NveDateTextMode.relative, 2);
    expect(NveDateTextMode.time, 3);
    expect(NveDateTextMode.date, 4);
    expect(NveDateTextMode.offset, 5);
  });

  test('formatDateText and formatIso8601Utc match Rust outputs across all modes', () {
    expect(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 900), '1:35');
    expect(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 1030), '1:05');
    expect(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 1095), '0:00');
    expect(_fmt(1000, 1095, NveDateTextMode.boundedCountdown, '--', 2000), '0:00');
    expect(_fmt(0, 0, NveDateTextMode.boundedCountdown, 'Done', 2000), 'Done');

    expect(_fmt(1000, 0, NveDateTextMode.timer, '--', 4665), '1:01:05');
    expect(_fmt(0, 1060, NveDateTextMode.timer, '--', 1000), '1:00');
    expect(_fmt(0, 1060, NveDateTextMode.timer, '--', 1075), '0:15');
    expect(_fmt(0, 0, NveDateTextMode.timer, 'Idle', 1000), 'Idle');

    expect(_fmt(0, 1045, NveDateTextMode.relative, '', 1000), '45s');
    expect(_fmt(0, 1300, NveDateTextMode.relative, '', 1000), '5m');
    expect(_fmt(0, 9100, NveDateTextMode.relative, '', 1000), '2h 15m');
    expect(_fmt(0, 1000 + 3 * 86400, NveDateTextMode.relative, '', 1000), '3d');
    expect(_fmt(0, 1000, NveDateTextMode.offset, '', 1000), 'now');
    expect(_fmt(0, 1300, NveDateTextMode.offset, '', 1000), '+5m');
    expect(_fmt(0, 700, NveDateTextMode.offset, '', 1000), '-5m');

    expect(_fmt(0, 1709215509, NveDateTextMode.time, '', 0), '14:05');
    expect(_fmt(0, 1709215509, NveDateTextMode.date, '', 0), '2024-02-29');
    expect(formatIso8601Utc(BigInt.from(1709215509)), '2024-02-29T14:05:09Z');
    expect(formatIso8601Utc(BigInt.from(-1)), '1969-12-31T23:59:59Z');

    // Negative years and extreme i64 epochs.
    final y0 = BigInt.parse('-62167219200');
    expect(formatIso8601Utc(y0), '0000-01-01T00:00:00Z');
    expect(formatIso8601Utc(y0 - BigInt.one), '-0001-12-31T23:59:59Z');
    expect(
      formatDateText(
        startEpochS: BigInt.zero,
        targetEpochS: y0 - BigInt.one,
        mode: NveDateTextMode.date,
        fallback: '',
        nowEpochS: BigInt.zero,
      ),
      '-0001-12-31',
    );
    final i64Min = dateTextI64BigInt(const Key64(0x00000000, 0x80000000));
    final i64Max = dateTextI64BigInt(const Key64(0xFFFFFFFF, 0x7FFFFFFF));
    expect(formatIso8601Utc(i64Min).endsWith('Z'), isTrue);
    expect(formatIso8601Utc(i64Max).endsWith('Z'), isTrue);
    expect(
      formatDateText(
        startEpochS: i64Min,
        targetEpochS: i64Max,
        mode: NveDateTextMode.boundedCountdown,
        fallback: '',
        nowEpochS: i64Max,
      ),
      '0:00',
    );
  });
}
