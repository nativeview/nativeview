import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_motion` library.
///
/// Opening `libnativeview_motion` dynamically links `libnv_runtime` and auto-registers the
/// Rust `Motion` physics/clock/drag solver on `libnv_runtime`'s router via its load-time constructor.
final class MotionModule {
  MotionModule._(this.library);

  /// The loaded `libnativeview_motion` dynamic library (also usable with `MotionClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_motion` from [path], auto-registering it on `libnv_runtime`.
  factory MotionModule.load(String path) => MotionModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers a fresh `Motion` service instance on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_motion_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_motion_reregister_runtime failed');
    }
  }

  /// Unregisters the `Motion` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_motion_unregister_runtime',
    );
    fn();
  }
}
