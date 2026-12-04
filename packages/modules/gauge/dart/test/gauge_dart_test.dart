import 'package:nve_gauge_dart/nve_gauge_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:test/test.dart';

void main() {
  test('GaugeTable generated mirror and style discriminants match Rust spec', () {
    expect(NveGaugeTables.all, hasLength(1));
    expect(GaugeTable.key, constId('nve.gauge'));
    expect(NveGaugeStyle.circular, 0);
    expect(NveGaugeStyle.circularCapacity, 1);
    expect(NveGaugeStyle.linear, 2);
    expect(NveGaugeStyle.linearCapacity, 3);
    expect(isCircularGaugeStyle(NveGaugeStyle.circular), isTrue);
    expect(isCircularGaugeStyle(NveGaugeStyle.circularCapacity), isTrue);
    expect(isCircularGaugeStyle(NveGaugeStyle.linear), isFalse);
    expect(isCapacityGaugeStyle(NveGaugeStyle.linearCapacity), isTrue);
  });

  test('normalizeGaugeFraction clamps and guards degenerate or non-finite inputs', () {
    expect(normalizeGaugeFraction(50.0, 0.0, 100.0), 0.5);
    expect(normalizeGaugeFraction(-10.0, 0.0, 100.0), 0.0);
    expect(normalizeGaugeFraction(150.0, 0.0, 100.0), 1.0);
    expect(normalizeGaugeFraction(0.0, -50.0, 50.0), 0.5);
    expect(normalizeGaugeFraction(5.0, 10.0, 10.0), 0.0);
    expect(normalizeGaugeFraction(5.0, 20.0, 10.0), 0.0);
    expect(normalizeGaugeFraction(double.nan, 0.0, 1.0), 0.0);
    expect(normalizeGaugeFraction(0.5, double.nan, 1.0), 0.0);
    expect(normalizeGaugeFraction(0.5, 0.0, double.infinity), 0.0);
    expect(normalizeGaugeFraction(double.negativeInfinity, 0.0, 1.0), 0.0);
    final nz = normalizeGaugeFraction(-0.0, 0.0, 1.0);
    expect(nz, 0.0);
    expect(nz.isNegative, isFalse);
  });
}
