import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_query` library.
final class QueryModule {
  QueryModule._(this.library);

  /// The loaded `libnativeview_query` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_query` from [path], auto-registering it on `libnv_runtime`.
  factory QueryModule.load(String path) => QueryModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers a fresh stateful `Query` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_query_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_query_reregister_runtime failed');
    }
  }

  /// Unregisters the `Query` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_query_unregister_runtime',
    );
    fn();
  }
}
