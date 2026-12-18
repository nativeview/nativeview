/// Web-safe byte-level service transport shared by generated Dart/Flutter caller clients.
library;

import 'dart:typed_data';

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
  Future<Uint8List> invokeAsync(int serviceId, int methodId, Uint8List request);

  /// Returns a [Stream] of raw push events emitted for [serviceId].
  Stream<NvRawHostEvent> events(int serviceId);
}
