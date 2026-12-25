import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_updater` library.
final class UpdaterModule {
  UpdaterModule._(this.library);

  /// Loaded `libnativeview_updater` dynamic library handle.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_updater` from [path], auto-registering it on `libnv_runtime`.
  factory UpdaterModule.load(String path) => UpdaterModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the Rust `DirectUpdaterEngine` on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_updater_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_updater_reregister_runtime failed');
    }
  }

  /// Unregisters the updater service from `libnv_runtime`.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_updater_unregister_runtime',
    );
    fn();
  }
}
