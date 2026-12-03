import 'package:test/test.dart';

import 'src/draw_list_suite.dart';

void main() {
  test('CanvasTable metadata, validateNveDrawList, and NveDrawList flat-op decoder suite', () {
    final c = CanvasCheck();
    runDrawListSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(100));
  });
}
