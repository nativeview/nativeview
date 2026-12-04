import 'package:test/test.dart';

import 'src/date_text_suite.dart';

void main() {
  test('DateTextTable mirror and formatDateText suite', () {
    final c = DateTextCheck();
    runDateTextSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(25));
  });
}
