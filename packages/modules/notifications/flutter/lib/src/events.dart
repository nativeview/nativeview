/// Push events (`clicked`, `dismissed`, `pushTokenChanged`, `pushReceived`) streamed by the native
/// notifications plugin over `EventChannel('io.github.nativeview.notifications/events')`.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_flutter/platform_errors.dart' show nvMapPlatformException;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

import 'codec.dart';

/// Default Flutter EventChannel name for native notification push events.
const String nvNotificationsFlutterEventsChannelName = 'io.github.nativeview.notifications/events';

/// One decoded push event from the native plugin: a [NotificationsClickedEvent],
/// [NotificationsDismissedEvent], [NotificationsPushTokenChangedEvent], or
/// [NotificationsPushReceivedEvent].
///
/// Every channel event is a two-element list `[name, payload]`: `payload` is the generated wire
/// encoding of the event's record (`NotificationEventRecord`, `PushRegistration`,
/// `PushMessageRecord`), or the plain notification id string for `dismissed`.
Object decodeNotificationsChannelEvent(Object? raw) {
  if (raw is! List<Object?> || raw.length != 2 || raw[0] is! String) {
    throw DirectException(ModStatus.codec.code, 'notifications event must be [name, payload]');
  }
  final name = raw[0]! as String;
  final payload = raw[1];
  return switch (name) {
    nvNotificationsEventClicked => NotificationsClickedEvent(
        event: decodeNotificationsWire(
          payload,
          NotificationEventRecord.decodeWire,
          'clicked event',
          validate: validateNotificationEvent,
        ),
      ),
    nvNotificationsEventDismissed => NotificationsDismissedEvent(id: _decodeDismissedId(payload)),
    nvNotificationsEventPushTokenChanged => NotificationsPushTokenChangedEvent(
        registration: decodeNotificationsWire(
          payload,
          PushRegistration.decodeWire,
          'pushTokenChanged event',
          validate: validatePushRegistration,
        ),
      ),
    nvNotificationsEventPushReceived => NotificationsPushReceivedEvent(
        message: decodeNotificationsWire(
          payload,
          PushMessageRecord.decodeWire,
          'pushReceived event',
          validate: validatePushMessage,
        ),
      ),
    _ => throw DirectException(ModStatus.codec.code, 'unknown notifications event "$name"'),
  };
}

String _decodeDismissedId(Object? payload) {
  if (payload is! String) {
    throw DirectException(ModStatus.codec.code, 'dismissed event payload must be the id string');
  }
  try {
    validateNotificationId(payload);
  } on DirectException catch (e) {
    throw DirectException(ModStatus.codec.code, 'dismissed event: ${e.message}');
  }
  return payload;
}

/// A decode or platform failure routed to the typed stream it belongs to (`name == null`: the
/// channel itself failed, which concerns every stream).
final class _RoutedError {
  const _RoutedError(this.name, this.error, this.stackTrace);

  final String? name;
  final Object error;
  final StackTrace stackTrace;
}

bool _sameRegistration(PushRegistration a, PushRegistration b) =>
    a.transport == b.transport &&
    a.token == b.token &&
    a.webPushP256dh == b.webPushP256dh &&
    a.webPushAuth == b.webPushAuth &&
    a.sandbox == b.sandbox;

/// Decoded native push events over one shared native subscription.
///
/// The native side is subscribed while any typed stream has a listener; every raw event is decoded
/// once. A malformed event becomes a [ModStatus.codec] error on the stream it was addressed to only;
/// events whose name cannot be determined go to [onUnroutableError]. The latest
/// `pushTokenChanged` registration is retained and replayed to each new [pushTokenChanged]
/// listener (the same registration is never delivered twice in a row to one listener).
final class NotificationsEventStream {
  NotificationsEventStream(this.channel, {this.onToken, this.onUnroutableError});

  /// Underlying [EventChannel] (`io.github.nativeview.notifications/events` by default).
  final EventChannel channel;

  /// Observes every decoded registration (e.g. to refresh a cached registration).
  final void Function(PushRegistration registration)? onToken;

  /// Receives decode failures of events without a recognizable name.
  final void Function(Object error, StackTrace stackTrace)? onUnroutableError;

  StreamSubscription<dynamic>? _native;
  NotificationsPushTokenChangedEvent? _retainedToken;

  late final StreamController<Object> _controller = StreamController<Object>.broadcast(
    onListen: () => _native = channel.receiveBroadcastStream().listen(_onRaw, onError: _onNativeError),
    onCancel: () {
      final native = _native;
      _native = null;
      if (native != null) unawaited(native.cancel());
    },
  );

  /// The retained registration replayed to new [pushTokenChanged] listeners.
  PushRegistration? get retainedRegistration => _retainedToken?.registration;

  /// Forgets the retained registration (after unregistering from push).
  void clearRetainedRegistration() => _retainedToken = null;

  void _onRaw(dynamic raw) {
    final name = raw is List<Object?> && raw.isNotEmpty && raw[0] is String ? raw[0]! as String : null;
    try {
      final event = decodeNotificationsChannelEvent(raw);
      if (event is NotificationsPushTokenChangedEvent) {
        _retainedToken = event;
        onToken?.call(event.registration);
      }
      _controller.add(event);
    } on DirectException catch (e, st) {
      const known = <String>{
        nvNotificationsEventClicked,
        nvNotificationsEventDismissed,
        nvNotificationsEventPushTokenChanged,
        nvNotificationsEventPushReceived,
      };
      if (name != null && known.contains(name)) {
        _controller.add(_RoutedError(name, e, st));
      } else {
        onUnroutableError?.call(e, st);
      }
    }
  }

  void _onNativeError(Object error, StackTrace st) {
    final mapped = switch (error) {
      PlatformException() => nvMapPlatformException(error),
      MissingPluginException(:final message) =>
        DirectException(ModStatus.unsupported.code, message ?? 'notifications plugin not registered'),
      _ => error,
    };
    _controller.add(_RoutedError(null, mapped, st));
  }

  Stream<T> _typed<T extends Object>(String name) => _controller.stream.transform(
        StreamTransformer<Object, T>.fromHandlers(
          handleData: (item, sink) {
            if (item is T) {
              sink.add(item);
            } else if (item is _RoutedError && (item.name == null || item.name == name)) {
              sink.addError(item.error, item.stackTrace);
            }
          },
        ),
      );

  Stream<NotificationsClickedEvent> get clicked => _typed(nvNotificationsEventClicked);

  Stream<NotificationsDismissedEvent> get dismissed => _typed(nvNotificationsEventDismissed);

  Stream<NotificationsPushReceivedEvent> get pushReceived => _typed(nvNotificationsEventPushReceived);

  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged =>
      Stream<NotificationsPushTokenChangedEvent>.multi((listener) {
        PushRegistration? last;
        void deliver(NotificationsPushTokenChangedEvent event) {
          if (last != null && _sameRegistration(last!, event.registration)) return;
          last = event.registration;
          listener.add(event);
        }

        final retained = _retainedToken;
        if (retained != null) deliver(retained);
        final sub = _typed<NotificationsPushTokenChangedEvent>(nvNotificationsEventPushTokenChanged)
            .listen(deliver, onError: listener.addError, onDone: listener.close);
        listener
          ..onCancel = sub.cancel
          ..onPause = sub.pause
          ..onResume = sub.resume;
      }, isBroadcast: true);
}
