import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_stepper_dart suite', () {
    final c = StepperCheck();
    runStepperSuite(c);
    expect(c.failures, isEmpty);
    expect(c.passed, greaterThan(0));
  });
}
