import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_color_picker_dart codec, policy, and style suite', () {
    final c = ColorPickerCheck();
    runColorPickerSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(25));
  });
}
