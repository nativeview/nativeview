import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('CheckboxTable, NvCheckboxState, NvCheckboxPolicy, and style helpers', () {
    final c = CheckboxCheck();
    runCheckboxSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(15));
  });
}
