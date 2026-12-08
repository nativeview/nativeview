import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_time_picker_dart suite', () {
    final c = TimePickerCheck();
    runTimePickerSuite(c);
    expect(c.failures, isEmpty);
    expect(c.passed, greaterThan(0));
  });
}
