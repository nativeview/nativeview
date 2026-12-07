import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('SliderTable, NvSliderPolicy, f32 codec, and range/quantize math', () {
    final c = SliderCheck();
    runSliderSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(20));
  });
}
