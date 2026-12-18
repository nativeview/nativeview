import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _SetAllowLoopbackNative = ffi.Int32 Function(ffi.Uint8);
typedef _SetAllowLoopbackDart = int Function(int);
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_http` library.
///
/// Opening `libnativeview_http` dynamically links `libnv_runtime` and auto-registers the Rust
/// `DirectHttpEngine` on `libnv_runtime`'s router via its load-time constructor.
final class HttpModule {
  HttpModule._(this.library);

  /// The loaded `libnativeview_http` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_http` from [path], auto-registering it on `libnv_runtime`.
  factory HttpModule.load(String path) => HttpModule._(ffi.DynamicLibrary.open(path));

  /// Toggles loopback `http://` access for local dev/test servers and re-registers the engine.
  void setAllowLoopback(bool allow) {
    final fn = library.lookupFunction<_SetAllowLoopbackNative, _SetAllowLoopbackDart>(
      'nv_mod_http_set_allow_loopback',
    );
    final rc = fn(allow ? 1 : 0);
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_http_set_allow_loopback failed');
    }
  }

  /// Unregisters the HTTP service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_http_unregister_runtime',
    );
    fn();
  }
}
