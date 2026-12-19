import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';

typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_document_extract` library.
///
/// Opening `libnativeview_document_extract` dynamically links `libnv_runtime` and auto-registers
/// the stateless Rust `DocumentExtract` service on `libnv_runtime`'s router via its load-time
/// constructor.
final class DocumentExtractModule {
  DocumentExtractModule._(this.library);

  /// The loaded `libnativeview_document_extract` dynamic library (also usable with
  /// `DocumentExtractClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_document_extract` from [path], auto-registering it on `libnv_runtime`.
  factory DocumentExtractModule.load(String path) =>
      DocumentExtractModule._(ffi.DynamicLibrary.open(path));

  /// Re-registers the stateless `DocumentExtract` service on `libnv_runtime`.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_document_extract_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_document_extract_reregister_runtime failed');
    }
  }

  /// Unregisters the `DocumentExtract` service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_document_extract_unregister_runtime',
    );
    fn();
  }
}
