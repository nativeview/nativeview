import 'package:nve_host/nve_host.dart';
import 'package:nve_progress_dart/nve_progress_dart.dart';
import 'package:test/test.dart';

void main() {
  test('ProgressTable generated mirror matches Rust spec', () {
    expect(NveProgressTables.all, hasLength(1));
    expect(ProgressTable.key, constId('nve.progress'));
    expect(ProgressTable.words, 8);
  });

  test('computeProgressFraction covers determinate, indeterminate, countsDown, and timer intervals', () {
    double? eval({
      double value = 0.0,
      double total = 1.0,
      bool indeterminate = false,
      bool countsDown = false,
      int start = 0,
      int end = 0,
      int now = 0,
    }) =>
        computeProgressFraction(
          value: value,
          total: total,
          indeterminate: indeterminate,
          countsDown: countsDown,
          timerStartS: BigInt.from(start),
          timerEndS: BigInt.from(end),
          nowEpochS: BigInt.from(now),
        );

    expect(eval(value: 50, total: 100, indeterminate: true), isNull);
    expect(eval(value: 50, total: 100, indeterminate: true, countsDown: true), isNull);

    expect(eval(value: 25, total: 100), 0.25);
    expect(eval(value: -5, total: 100), 0.0);
    expect(eval(value: 250, total: 100), 1.0);
    expect(eval(value: double.nan, total: 100), 0.0);
    expect(eval(value: 10, total: 0), 0.0);
    expect(eval(value: 10, total: -4, countsDown: true), 0.0);
    expect(eval(value: 25, total: 100, countsDown: true), 0.75);

    expect(eval(start: 1000, end: 1100, now: 900), 0.0);
    expect(eval(start: 1000, end: 1100, now: 1025), 0.25);
    expect(eval(start: 1000, end: 1100, now: 1200), 1.0);
    expect(eval(start: 1000, end: 1100, now: 1025, countsDown: true), 0.75);

    // Extreme signed 64-bit timer range does not overflow.
    final i64Min = signedI64BigInt(const Key64(0x00000000, 0x80000000));
    final i64Max = signedI64BigInt(const Key64(0xFFFFFFFF, 0x7FFFFFFF));
    final mid = computeProgressFraction(
      value: 0,
      total: 1,
      indeterminate: false,
      countsDown: false,
      timerStartS: i64Min,
      timerEndS: i64Max,
      nowEpochS: BigInt.zero,
    );
    expect(mid, closeTo(0.5, 1e-6));
  });
}
