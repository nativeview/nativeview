// Dart VM entry: `dart run test/host_test.dart` (throws on any failure).
import 'src/ffi_suite.dart';
import 'src/hybrid_ffi_edge_suite.dart';
import 'src/hybrid_ffi_suite.dart';
import 'src/suites.dart';

void main() {
  final c = runAll();
  runFfi(c); // VM only: the web entry never imports `dart:ffi`
  runHybridFfi(c); // VM only: exercises `HybridArena`, `NvValueTree`
  runHybridFfiEdgeCases(c); // VM only: negative paths, alignment, signed size bounds
  c.finish('nativeview_host (vm)');
}
