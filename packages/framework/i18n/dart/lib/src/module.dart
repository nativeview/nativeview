import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_i18n` library.
final class I18nModule {
  I18nModule._(this.library);

  /// The loaded `libnativeview_i18n` dynamic library.
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_i18n` from [path], auto-registering it on `libnv_runtime`.
  factory I18nModule.load(String path) => I18nModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the `I18n` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_i18n_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_i18n_reregister_runtime failed');
    }
  }

  /// Unregisters the `I18n` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_i18n_unregister_runtime',
    );
    fn();
  }
}
