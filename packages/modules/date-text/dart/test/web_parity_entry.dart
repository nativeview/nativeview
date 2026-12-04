// Dart-web / VM parity entry: `dart compile js -O2 -o out.js test/web_parity_entry.dart && node out.js`.
import 'src/date_text_suite.dart';

void main(List<String> args) {
  final c = DateTextCheck();
  runDateTextSuite(c);
  final web = identical(0, 0.0);
  print('nativeview_date_text_dart (${web ? 'js' : 'vm'}): ${c.passed} checks passed, ${c.failed} failed');
  if (!args.contains('--vm') && !web) {
    throw StateError('web_parity_entry must run compiled to JavaScript (or pass --vm)');
  }
  if (c.failed != 0) {
    throw StateError('failures:\n${c.failures.join('\n')}');
  }
}
