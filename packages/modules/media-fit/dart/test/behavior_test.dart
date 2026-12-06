import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_media_fit_dart value sets, placement, scaling, and sampling suite', () {
    final c = MediaFitCheck();
    runMediaFitSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(25));
  });
}
