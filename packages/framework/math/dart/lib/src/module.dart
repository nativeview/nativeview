import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_math` library.
///
/// Opening `libnativeview_math` dynamically links `libnv_runtime` and auto-registers the
/// stateless Rust `Math` service on `libnv_runtime`'s router via its load-time constructor.
final class MathModule {
  MathModule._(this.library);

  /// The loaded `libnativeview_math` dynamic library (also usable with `MathClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_math` from [path], auto-registering it on `libnv_runtime`.
  factory MathModule.load(String path) => MathModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the stateless `Math` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_math_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_math_reregister_runtime failed');
    }
  }

  /// Unregisters the `Math` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_math_unregister_runtime',
    );
    fn();
  }
}
