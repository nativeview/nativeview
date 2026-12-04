import 'package:test/test.dart';

import 'src/progress_suite.dart';

void main() {
  test('ProgressTable mirror and computeProgressFraction suite', () {
    final c = ProgressCheck();
    runProgressSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(15));
  });
}
