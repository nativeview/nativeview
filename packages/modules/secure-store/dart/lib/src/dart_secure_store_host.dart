/// Dart Direct-First Hybrid FFI SecureStore host leaf (`HybridSecureStoreHost`).
///
/// Never falls back silently to plaintext disk storage: when no OS keychain/keystore delegate is
/// bound, every operation fails cleanly with `ModStatus.unsupported` (`-2`).
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/nv_host_ffi.dart' show NvSurfaceToken;

import 'secure_store_hybrid.generated.dart';

/// Validates non-empty `(service, account)` identifiers with zero embedded NUL code units.
void validateSecureStoreKey(String service, String account) {
  if (service.isEmpty || account.isEmpty) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'secure-store service and account must be non-empty',
    );
  }
  if (service.contains('\u0000') || account.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'secure-store service and account must not contain NUL characters',
    );
  }
}

/// Platform OS Keychain / Keystore / Credential Manager backend bound by a Dart/Flutter host.
abstract interface class SecureStoreBackend {
  /// Returns stored secret bytes for `(service, account)`, or `null` when absent.
  Uint8List? get(String service, String account);

  /// Stores or overwrites [secret] for `(service, account)`.
  void set(String service, String account, Uint8List secret);

  /// Deletes the secret for `(service, account)`; returns `true` if an entry existed.
  bool delete(String service, String account);
}

/// Honest default backend when no OS keychain/keystore delegate is attached (zero plaintext fallback).
final class UnsupportedSecureStoreBackend implements SecureStoreBackend {
  const UnsupportedSecureStoreBackend();

  Never _unsupported() => throw DirectException(
        ModStatus.unsupported.code,
        'no OS keychain/keystore backend bound (plaintext fallback is forbidden)',
      );

  @override
  Uint8List? get(String service, String account) => _unsupported();

  @override
  void set(String service, String account, Uint8List secret) => _unsupported();

  @override
  bool delete(String service, String account) => _unsupported();
}

/// Explicit opt-in in-memory [SecureStoreBackend] for tests ONLY (never used as a default).
///
/// Copies byte buffers defensively on both [set] and [get] so external mutations cannot alias
/// stored secrets.
final class InMemorySecureStoreBackend implements SecureStoreBackend {
  final Map<(String, String), Uint8List> _entries = <(String, String), Uint8List>{};

  int get entryCount => _entries.length;

  @override
  Uint8List? get(String service, String account) {
    final stored = _entries[(service, account)];
    return stored == null ? null : Uint8List.fromList(stored);
  }

  @override
  void set(String service, String account, Uint8List secret) {
    _entries[(service, account)] = Uint8List.fromList(secret);
  }

  @override
  bool delete(String service, String account) => _entries.remove((service, account)) != null;
}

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
