import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_segmented_control_dart codec, navigation, policy, and style suite', () {
    final c = SegmentedCheck();
    runSegmentedControlSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(30));
  });
}
