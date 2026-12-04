import 'package:test/test.dart';

import 'src/toggle_suite.dart';

void main() {
  test('ToggleTable generated mirror suite', () {
    final c = ToggleCheck();
    runToggleSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(10));
  });
}
