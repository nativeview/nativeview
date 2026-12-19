import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_icons` library.
///
/// Opening `libnativeview_icons` dynamically links `libnv_runtime` and auto-registers the Rust
/// `Icons` service on `libnv_runtime`'s router via its load-time constructor.
final class IconsModule {
  IconsModule._(this.library);

  /// The loaded `libnativeview_icons` dynamic library (also usable with `IconsClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_icons` from [path], auto-registering it on `libnv_runtime`.
  factory IconsModule.load(String path) => IconsModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `Icons` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_icons_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_icons_reregister_runtime failed');
    }
  }

  /// Unregisters the `Icons` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_icons_unregister_runtime',
    );
    fn();
  }
}
