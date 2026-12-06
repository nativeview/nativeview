import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_progress_dart/nativeview_progress_dart.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class ProgressCheck {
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

void runProgressSuite(ProgressCheck c) {
  c.eq(NvProgressTables.all.length, 1, 'NvProgressTables.all length');
  c.eq(ProgressTable.key, constId('nv.progress'), 'ProgressTable.key');
  c.eq(ProgressTable.words, 8, 'ProgressTable.words');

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

  c.eq(eval(value: 50, total: 100, indeterminate: true), null, 'indeterminate -> null');
  c.eq(eval(value: 50, total: 100, indeterminate: true, countsDown: true), null, 'indeterminate countdown -> null');

  c.eq(eval(value: 25, total: 100), 0.25, 'determinate 25%');
  c.eq(eval(value: -5, total: 100), 0.0, 'negative value -> 0');
  c.eq(eval(value: 250, total: 100), 1.0, 'overflow value -> 1');
  c.eq(eval(value: double.nan, total: 100), 0.0, 'NaN value -> 0');
  c.eq(eval(value: 10, total: 0), 0.0, 'zero total -> 0');
  c.eq(eval(value: 10, total: -4, countsDown: true), 0.0, 'negative total -> 0');
  c.eq(eval(value: 25, total: 100, countsDown: true), 0.75, 'countsDown 75%');

  c.eq(eval(start: 1000, end: 1100, now: 900), 0.0, 'timer before start');
  c.eq(eval(start: 1000, end: 1100, now: 1025), 0.25, 'timer 25%');
  c.eq(eval(start: 1000, end: 1100, now: 1200), 1.0, 'timer after end');
  c.eq(eval(start: 1000, end: 1100, now: 1025, countsDown: true), 0.75, 'timer countdown 75%');

  final i64Min = const Key64(0x00000000, 0x80000000).toSignedBigInt();
  final i64Max = const Key64(0xFFFFFFFF, 0x7FFFFFFF).toSignedBigInt();
  final mid = computeProgressFraction(
    value: 0,
    total: 1,
    indeterminate: false,
    countsDown: false,
    timerStartS: i64Min,
    timerEndS: i64Max,
    nowEpochS: BigInt.zero,
  );
  c.that(mid != null && (mid - 0.5).abs() < 1e-6, 'extreme i64 midpoint ~0.5: got $mid');
}
