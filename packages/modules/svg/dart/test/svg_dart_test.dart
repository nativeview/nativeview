import 'package:test/test.dart';

import 'src/svg_picture_suite.dart';

void main() {
  test('SvgTable metadata, NveSvgPicture decoder, and svg helper parity', () {
    final c = SvgCheck();
    runSvgPictureSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(50));
  });
}
