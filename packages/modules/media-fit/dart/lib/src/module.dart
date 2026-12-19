import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_media_fit` library.
///
/// Opening `libnativeview_media_fit` dynamically links `libnv_runtime` and auto-registers the
/// stateless Rust `MediaFit` service on `libnv_runtime`'s router via its load-time constructor.
final class MediaFitModule {
  MediaFitModule._(this.library);

  /// The loaded `libnativeview_media_fit` dynamic library (also usable with `MediaFitClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_media_fit` from [path], auto-registering it on `libnv_runtime`.
  factory MediaFitModule.load(String path) => MediaFitModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the stateless `MediaFit` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_media_fit_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_media_fit_reregister_runtime failed');
    }
  }

  /// Unregisters the `MediaFit` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_media_fit_unregister_runtime',
    );
    fn();
  }
}
