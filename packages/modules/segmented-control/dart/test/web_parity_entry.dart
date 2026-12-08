// Dart-web / VM parity entry: `dart compile js -O2 -o out.js test/web_parity_entry.dart && node out.js`.
import 'src/suite.dart';

void main(List<String> args) {
  final c = SegmentedCheck();
  runSegmentedControlSuite(c);
  final web = identical(0, 0.0);
  print('nativeview_segmented_control_dart (${web ? 'js' : 'vm'}): ${c.passed} checks passed, ${c.failed} failed');
  if (!args.contains('--vm') && !web) {
    throw StateError('web_parity_entry must run compiled to JavaScript (or pass --vm)');
  }
  if (c.failed != 0) {
    throw StateError('failures:\n${c.failures.join('\n')}');
  }
}
