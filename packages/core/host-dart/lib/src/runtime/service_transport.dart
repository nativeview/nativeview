/// Web-safe byte-level service transport shared by generated Dart/Flutter caller clients.
library;

import 'dart:typed_data';

import '../codec/key64.dart';

/// Cooperative cancellation token passed to [NvServiceTransport.invokeAsync].
final class NvCancelToken {
  bool _cancelled = false;
  final List<void Function()> _listeners = <void Function()>[];

  /// Whether [cancel] has been called.
  bool get isCancelled => _cancelled;

  /// Marks this token cancelled and invokes all registered cancellation callbacks once.
  void cancel() {
    if (_cancelled) return;
    _cancelled = true;
    final cbs = List<void Function()>.of(_listeners);
    _listeners.clear();
    for (final cb in cbs) {
      cb();
    }
  }

  /// Registers [callback] to run on cancellation (runs immediately if already cancelled).
  /// Returns an unregister function.
  void Function() onCancel(void Function() callback) {
    if (_cancelled) {
      callback();
      return () {};
    }
    _listeners.add(callback);
    return () => _listeners.remove(callback);
  }
}

/// One raw push event delivered over an [NvServiceTransport].
final class NvRawHostEvent {
  const NvRawHostEvent({
    required this.serviceId,
    required this.eventId,
    required this.flags,
    required this.payload,
  });

  final int serviceId;
  final int eventId;
  final int flags;
  final Uint8List payload;
}

/// Abstract service transport shared by generated Dart caller clients.
abstract interface class NvServiceTransport {
  /// Synchronously invokes `(serviceId, methodId, request)` returning reply bytes.
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request);

  /// Asynchronously invokes `(serviceId, methodId, request)` returning a [Future] of reply bytes.
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  });

  /// Returns a [Stream] of raw push events emitted for [serviceId].
  Stream<NvRawHostEvent> events(int serviceId);
}

/// Optional interface implemented by runtime router transports that verify client schema hashes.
abstract interface class NvSchemaVerifyingTransport {
  void verifySchema(int serviceId, Key64 schemaHash, String serviceName);
}

/// Default schema verification dispatch on any [NvServiceTransport] (no-op for mock transports).
extension NvServiceTransportSchemaExt on NvServiceTransport {
  void verifySchema(int serviceId, Key64 schemaHash, String serviceName) {
    final self = this;
    if (self is NvSchemaVerifyingTransport) {
      self.verifySchema(serviceId, schemaHash, serviceName);
    }
  }
}

/// Optional zero-copy extension interface implemented by native transports (such as
/// `NvRuntimeRouterTransport`) so generated clients can decode replies straight out of native
/// scratch or owned `NvOwnedBuf` memory without an intermediate `Uint8List` copy.
abstract interface class NvDirectDecodeTransport implements NvServiceTransport {
  /// Synchronously invokes `(serviceId, methodId, request)` and invokes [decode] with a borrowed
  /// view of the reply bytes (0 intermediate `Uint8List` copy).
  T invokeSyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode,
  );

  /// Asynchronously invokes `(serviceId, methodId, request)` and invokes [decode] with the reply
  /// bytes (borrowed when `releaseAfterDecode == true` and released deterministically on return;
  /// zero-copy owned external typed data when `releaseAfterDecode == false`).
  Future<T> invokeAsyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode, {
    NvCancelToken? cancelToken,
    bool releaseAfterDecode = true,
  });
}

/// Zero-copy decode dispatch helpers available on every [NvServiceTransport] (routes to
/// [NvDirectDecodeTransport] when supported, falling back cleanly for mock transports).
extension NvServiceTransportDecoded on NvServiceTransport {
  T invokeSyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode,
  ) {
    final self = this;
    if (self is NvDirectDecodeTransport) {
      return self.invokeSyncDecoded(serviceId, methodId, request, decode);
    }
    return decode(invokeSync(serviceId, methodId, request), false);
  }

  Future<T> invokeAsyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode, {
    NvCancelToken? cancelToken,
    bool releaseAfterDecode = true,
  }) {
    final self = this;
    if (self is NvDirectDecodeTransport) {
      return self.invokeAsyncDecoded(
        serviceId,
        methodId,
        request,
        decode,
        cancelToken: cancelToken,
        releaseAfterDecode: releaseAfterDecode,
      );
    }
    return invokeAsync(serviceId, methodId, request, cancelToken: cancelToken)
        .then((bytes) => decode(bytes, false));
  }
}

/// Isolate-wide registry of in-process module providers and the default [NvServiceTransport] used
/// by zero-argument generated client constructors (`<Name>Client()`).
abstract final class NvServiceRegistry {
  static final Map<int, Object> _providers = <int, Object>{};
  static NvServiceTransport? _defaultTransport;

  /// Registers an in-process provider for [serviceId] (zero FFI hop).
  static void registerProvider(int serviceId, Object provider) {
    _providers[serviceId] = provider;
  }

  /// Unregisters the in-process provider for [serviceId].
  static void unregisterProvider(int serviceId) {
    _providers.remove(serviceId);
  }

  /// Returns the registered in-process provider for [serviceId] if it matches [T].
  static T? provider<T>(int serviceId) {
    final raw = _providers[serviceId];
    return raw is T ? raw : null;
  }

  /// Sets (or clears with `null`) the default [NvServiceTransport].
  static void setDefaultTransport(NvServiceTransport? transport) {
    _defaultTransport = transport;
  }

  /// Returns the registered default [NvServiceTransport], if any.
  static NvServiceTransport? get defaultTransport => _defaultTransport;

  /// Removes all registered providers and clears the default transport (for tests).
  static void clear() {
    _providers.clear();
    _defaultTransport = null;
  }
}
