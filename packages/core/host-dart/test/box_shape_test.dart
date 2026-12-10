import 'dart:io';

import 'package:nativeview_host/ffi.dart';

import 'src/box_shape_ffi_suite.dart';
import 'src/check.dart';

String _runtimeLib() {
  final fromEnv = Platform.environment['NV_RUNTIME_LIB'];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? 'nv_runtime.dll' : Platform.isMacOS ? 'libnv_runtime.dylib' : 'libnv_runtime.so';
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      final path = '${dir.path}/target/debug/$name';
      if (File(path).existsSync()) return path;
      break;
    }
  }
  throw StateError('$name not found: set NV_RUNTIME_LIB or run `cargo build -p nativeview-runtime-cdylib`');
}

void main() {
  final c = Check();
  final api = RuntimeApi.open(_runtimeLib());
  final session = RuntimeSession(api, width: 240, height: 120, scaleFactor: 1);
  try {
    runBoxShapeFfi(c, api, session);
  } finally {
    session.dispose();
  }
  // A disposed session must not lazily allocate a resolver (its native scratch would leak).
  final fresh = RuntimeSession(api, width: 10, height: 10, scaleFactor: 1)..dispose();
  c.throwsA<StateError>(() => fresh.boxShapes, 'boxShapes after dispose throws');
  c.throwsA<StateError>(() => session.boxShapes, 'boxShapes after dispose of a used session throws');
  c.failures.forEach(stderr.writeln);
  stdout.writeln('nativeview_host box_shape ffi: ${c.passed} checks passed, ${c.failed} failed');
  if (c.failed != 0) exitCode = 1;
}
