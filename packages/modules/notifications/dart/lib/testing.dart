/// Native-only (`dart:ffi`) test support: a Direct-FFI event sink that decodes every notifications
/// push event it receives, for asserting what `DartNotificationsHost.attachEventSink` delivers to
/// the runtime.
library;

import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'src/notifications_hybrid.generated.dart';

/// One push event received by a [NotificationsEventCapture].
final class CapturedNotificationsEvent {
  const CapturedNotificationsEvent(this.event, {required this.surfaceId, required this.retained});

  /// The decoded [NotificationsClickedEvent], [NotificationsDismissedEvent],
  /// [NotificationsPushTokenChangedEvent], or [NotificationsPushReceivedEvent].
  final Object event;

  /// Target surface (`0`: broadcast to every surface).
  final int surfaceId;

  /// Whether the event carried the retained flag (replayed to surfaces that attach later).
  final bool retained;
}

/// [NvDirectEventSink] backed by an isolate-local callback that decodes every notifications event
/// into [events]. Call [close] when done; the sink must not be used afterwards.
final class NotificationsEventCapture {
  NotificationsEventCapture() {
    _callable = ffi.NativeCallable<NvDirectEventSinkNative>.isolateLocal(
      _emit,
      exceptionalReturn: -8, // ModStatus.internalError (a constant is required here)
    );
  }

  late final ffi.NativeCallable<NvDirectEventSinkNative> _callable;

  /// Every event received, in delivery order.
  final List<CapturedNotificationsEvent> events = <CapturedNotificationsEvent>[];

  /// Status returned to the emitter (a negative value simulates a sink that rejects events).
  int status = ModStatus.ok.code;

  /// The sink to attach (e.g. `DartNotificationsHost.attachEventSink(capture.sink)`).
  NvDirectEventSink get sink => ffi.Struct.create<NvDirectEventSink>()
    ..sinkCtx = ffi.nullptr
    ..emitFn = _callable.nativeFunction;

  /// Received events of type [T], in delivery order.
  List<T> of<T>() => events.map((e) => e.event).whereType<T>().toList(growable: false);

  List<NotificationEventRecord> get clicked =>
      of<NotificationsClickedEvent>().map((e) => e.event).toList(growable: false);

  List<String> get dismissed =>
      of<NotificationsDismissedEvent>().map((e) => e.id).toList(growable: false);

  List<PushRegistration> get tokens =>
      of<NotificationsPushTokenChangedEvent>().map((e) => e.registration).toList(growable: false);

  List<PushMessageRecord> get pushes =>
      of<NotificationsPushReceivedEvent>().map((e) => e.message).toList(growable: false);

  void close() => _callable.close();

  int _emit(
    ffi.Pointer<ffi.Void> ctx,
    NvSurfaceToken target,
    int serviceId,
    int eventId,
    int flags,
    ffi.Pointer<ffi.Uint8> ptr,
    int len,
  ) {
    final bytes = directTryReadBorrowedBytes(ptr, len);
    if (serviceId != NotificationsHostRegistration.serviceId || bytes == null) {
      return ModStatus.invalidArg.code;
    }
    final Object event = switch (eventId) {
      NotificationsClickedEvent.eventId => NotificationsClickedEvent.decodeWire(bytes),
      NotificationsDismissedEvent.eventId => NotificationsDismissedEvent.decodeWire(bytes),
      NotificationsPushTokenChangedEvent.eventId => NotificationsPushTokenChangedEvent.decodeWire(bytes),
      NotificationsPushReceivedEvent.eventId => NotificationsPushReceivedEvent.decodeWire(bytes),
      _ => throw ArgumentError.value(eventId, 'eventId', 'unknown notifications event'),
    };
    events.add(CapturedNotificationsEvent(
      event,
      surfaceId: target.surfaceId,
      retained: flags & nvDirectEventFlagRetained != 0,
    ));
    return status;
  }
}
