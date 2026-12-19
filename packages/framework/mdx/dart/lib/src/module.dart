import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_mdx` library.
final class MdxModule {
  MdxModule._(this.library);

  /// The loaded `libnativeview_mdx` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_mdx` from [path], auto-registering it on `libnv_runtime`.
  factory MdxModule.load(String path) => MdxModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `Mdx` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_mdx_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_mdx_reregister_runtime failed');
    }
  }

  /// Unregisters the `Mdx` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_mdx_unregister_runtime',
    );
    fn();
  }
}
