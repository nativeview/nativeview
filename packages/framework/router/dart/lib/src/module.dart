import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_router` library.
final class RouterModule {
  RouterModule._(this.library);

  /// The loaded `libnativeview_router` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_router` from [path], auto-registering it on `libnv_runtime`.
  factory RouterModule.load(String path) => RouterModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers a fresh stateful `Router` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_router_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_router_reregister_runtime failed');
    }
  }

  /// Unregisters the `Router` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_router_unregister_runtime',
    );
    fn();
  }
}
