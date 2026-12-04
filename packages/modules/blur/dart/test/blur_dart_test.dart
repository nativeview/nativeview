import 'package:test/test.dart';

import 'src/blur_suite.dart';

void main() {
  test('BlurSurfaceTable mirror and nvBlurSigma suite', () {
    final c = BlurCheck();
    runBlurSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(15));
  });
}
