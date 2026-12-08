/// Dart Direct-First Hybrid FFI SecureStore host leaf (`HybridSecureStoreHost`).
///
/// Never falls back silently to plaintext disk storage: when no OS keychain/keystore delegate is
/// bound, every operation fails cleanly with `ModStatus.unsupported` (`-2`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'adapter.dart';
import 'secure_store_hybrid.generated.dart';

/// Dart Direct-FFI [HybridSecureStoreHost] enforcing key validation and zero plaintext fallback.
final class DartSecureStoreHost extends HybridSecureStoreHost {
  DartSecureStoreHost({SecureStoreBackend? backend})
      : _backend = backend ?? const UnsupportedSecureStoreBackend();

  SecureStoreBackend _backend;

  SecureStoreBackend get backend => _backend;

  set backend(SecureStoreBackend value) {
    _backend = value;
  }

  @override
  Uint8List? getValue(NvSurfaceToken surface, String service, String account) {
    validateSecureStoreKey(service, account);
    final raw = _backend.get(service, account);
    return raw == null ? null : Uint8List.fromList(raw);
  }

  @override
  void setValue(NvSurfaceToken surface, String service, String account, Uint8List secret) {
    validateSecureStoreKey(service, account);
    _backend.set(service, account, Uint8List.fromList(secret));
  }

  @override
  bool delete(NvSurfaceToken surface, String service, String account) {
    validateSecureStoreKey(service, account);
    return _backend.delete(service, account);
  }
}
