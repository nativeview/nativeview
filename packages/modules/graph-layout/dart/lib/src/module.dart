import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_graph_layout` library.
///
/// Opening `libnativeview_graph_layout` dynamically links `libnv_runtime` and auto-registers the
/// Rust `GraphLayout` service on `libnv_runtime`'s router via its load-time constructor.
final class GraphLayoutModule {
  GraphLayoutModule._(this.library);

  /// The loaded `libnativeview_graph_layout` dynamic library (also usable with `GraphLayoutClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_graph_layout` from [path], auto-registering it on `libnv_runtime`.
  factory GraphLayoutModule.load(String path) => GraphLayoutModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `GraphLayout` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_graph_layout_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_graph_layout_reregister_runtime failed');
    }
  }

  /// Unregisters the `GraphLayout` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_graph_layout_unregister_runtime',
    );
    fn();
  }
}
