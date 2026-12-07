import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_select_dart codec, policy, and style suite', () {
    final c = SelectCheck();
    runSelectSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(15));
  });
}
