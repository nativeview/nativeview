import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_vault` library.
final class VaultModule {
  VaultModule._(this.library);

  /// The loaded `libnativeview_vault` dynamic library (also usable with `VaultClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_vault` from [path], auto-registering it on `libnv_runtime`.
  factory VaultModule.load(String path) => VaultModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `Vault` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_vault_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_vault_reregister_runtime failed');
    }
  }

  /// Unregisters the `Vault` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_vault_unregister_runtime',
    );
    fn();
  }
}
