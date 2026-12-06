import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('TextInputTable metadata, generated hints, and NvControlledText suite', () {
    final c = TextInputCheck();
    runTextInputSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(35));
  });
}
