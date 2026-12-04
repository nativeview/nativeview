import 'package:test/test.dart';

import 'src/gauge_suite.dart';

void main() {
  test('GaugeTable mirror and normalizeGaugeFraction suite', () {
    final c = GaugeCheck();
    runGaugeSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(15));
  });
}
