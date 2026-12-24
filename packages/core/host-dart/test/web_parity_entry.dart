// Dart-web entry: `dart compile js -O2 -o out.js test/web_parity_entry.dart && node out.js`.
// Runs the exact VM suite on JS numbers; an uncaught error makes node exit non-zero.
import 'src/suites.dart';

void main() {
  final c = runAll();
  final web = identical(0, 0.0);
  if (!web) {
    throw StateError('web_parity_entry must run compiled to JavaScript');
  }
  c.finish('nativeview_host (js)');
}
