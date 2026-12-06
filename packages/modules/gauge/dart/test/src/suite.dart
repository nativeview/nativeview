import 'package:nativeview_gauge_dart/nativeview_gauge_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class GaugeCheck {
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

void runGaugeSuite(GaugeCheck c) {
  c.eq(NvGaugeTables.all.length, 1, 'NvGaugeTables.all length');
  c.eq(GaugeTable.key, constId('nv.gauge'), 'GaugeTable.key');
  c.eq(NvGaugeStyle.circular, 0, 'circular discriminant');
  c.eq(NvGaugeStyle.circularCapacity, 1, 'circularCapacity discriminant');
  c.eq(NvGaugeStyle.linear, 2, 'linear discriminant');
  c.eq(NvGaugeStyle.linearCapacity, 3, 'linearCapacity discriminant');
  c.that(isCircularGaugeStyle(NvGaugeStyle.circular), 'circular is circular');
  c.that(isCircularGaugeStyle(NvGaugeStyle.circularCapacity), 'circularCapacity is circular');
  c.that(!isCircularGaugeStyle(NvGaugeStyle.linear), 'linear not circular');
  c.that(isCapacityGaugeStyle(NvGaugeStyle.linearCapacity), 'linearCapacity is capacity');

  c.eq(normalizeGaugeFraction(50.0, 0.0, 100.0), 0.5, 'mid fraction');
  c.eq(normalizeGaugeFraction(-10.0, 0.0, 100.0), 0.0, 'below min clamps to 0');
  c.eq(normalizeGaugeFraction(150.0, 0.0, 100.0), 1.0, 'above max clamps to 1');
  c.eq(normalizeGaugeFraction(0.0, -50.0, 50.0), 0.5, 'signed range');
  c.eq(normalizeGaugeFraction(5.0, 10.0, 10.0), 0.0, 'equal bounds -> 0');
  c.eq(normalizeGaugeFraction(5.0, 20.0, 10.0), 0.0, 'reversed bounds -> 0');
  c.eq(normalizeGaugeFraction(double.nan, 0.0, 1.0), 0.0, 'NaN value -> 0');
  c.eq(normalizeGaugeFraction(0.5, double.nan, 1.0), 0.0, 'NaN min -> 0');
  c.eq(normalizeGaugeFraction(0.5, 0.0, double.infinity), 0.0, 'Inf max -> 0');
  c.eq(normalizeGaugeFraction(double.negativeInfinity, 0.0, 1.0), 0.0, '-Inf value -> 0');
  final nz = normalizeGaugeFraction(-0.0, 0.0, 1.0);
  c.eq(nz, 0.0, 'negative zero normalized');
  c.that(!nz.isNegative, 'normalized zero is non-negative');
}
