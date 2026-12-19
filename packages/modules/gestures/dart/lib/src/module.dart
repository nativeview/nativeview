import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_gestures` library.
final class GesturesModule {
  GesturesModule._(this.library);

  /// The loaded `libnativeview_gestures` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_gestures` from [path], auto-registering it on `libnv_runtime`.
  factory GesturesModule.load(String path) => GesturesModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `Gestures` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_gestures_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_gestures_reregister_runtime failed');
    }
  }

  /// Unregisters the `Gestures` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_gestures_unregister_runtime',
    );
    fn();
  }
}
