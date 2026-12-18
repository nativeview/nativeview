/// Web-safe byte-level service transport shared by generated Dart/Flutter caller clients.
library;

import 'dart:typed_data';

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
