import 'package:test/test.dart';

import 'src/charts_suite.dart';

void main() {
  test('ChartTable, NveChartSpec validation/codec, axes, and layout suite', () {
    final c = ChartsCheck();
    runChartsSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(45));
  });
}
