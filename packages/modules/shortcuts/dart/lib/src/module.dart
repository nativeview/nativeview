import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_shortcuts` library.
///
/// Opening `libnativeview_shortcuts` dynamically links `libnv_runtime` and auto-registers the
/// Rust `Shortcuts` service on `libnv_runtime`'s router via its load-time constructor.
final class ShortcutsModule {
  ShortcutsModule._(this.library);

  /// The loaded `libnativeview_shortcuts` dynamic library (also usable with `ShortcutsClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_shortcuts` from [path], auto-registering it on `libnv_runtime`.
  factory ShortcutsModule.load(String path) => ShortcutsModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers a fresh `Shortcuts` service instance on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_shortcuts_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_shortcuts_reregister_runtime failed');
    }
  }

  /// Unregisters the `Shortcuts` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_shortcuts_unregister_runtime',
    );
    fn();
  }
}
