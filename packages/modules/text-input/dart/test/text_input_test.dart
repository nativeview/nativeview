import 'package:test/test.dart';

import 'src/text_input_suite.dart';

void main() {
  test('TextInputTable metadata, generated hints, and NveControlledText suite', () {
    final c = TextInputCheck();
    runTextInputSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(35));
  });
}
