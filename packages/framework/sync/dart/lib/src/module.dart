import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_sync` library.
///
/// Opening `libnativeview_sync` dynamically links `libnv_runtime` and auto-registers
/// the stateful Rust `Sync` service (and push event sink) on `libnv_runtime`'s router.
final class SyncModule {
  SyncModule._(this.library);

  /// The loaded `libnativeview_sync` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_sync` from [path], auto-registering it on `libnv_runtime`.
  factory SyncModule.load(String path) => SyncModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers a fresh stateful `Sync` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_sync_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_sync_reregister_runtime failed');
    }
  }

  /// Unregisters the `Sync` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_sync_unregister_runtime',
    );
    fn();
  }
}
