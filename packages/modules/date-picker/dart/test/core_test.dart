import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_date_picker_dart calendar, policy, and style suite', () {
    final c = DatePickerCheck();
    runDatePickerSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(20));
  });
}
