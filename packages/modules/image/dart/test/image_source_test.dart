import 'package:test/test.dart';

import 'src/image_suite.dart';

void main() {
  test('ImageTable metadata and nve.res.image_src wire codec suite', () {
    final c = ImageCheck();
    runImageSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(25));
  });
}
