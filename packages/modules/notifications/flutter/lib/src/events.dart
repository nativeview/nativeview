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

/// Lazily subscribed broadcast stream of decoded native push events.
///
/// The native side subscribes on the first listener and unsubscribes after the last one cancels.
/// On subscribe it replays the retained `pushTokenChanged` registration (when registered).
/// Malformed events surface as [DirectException] stream errors with [ModStatus.codec].
final class NotificationsEventStream {
  NotificationsEventStream(this.channel);

  /// Underlying [EventChannel] (`io.github.nativeview.notifications/events` by default).
  final EventChannel channel;

  late final Stream<Object> events = channel
      .receiveBroadcastStream()
      .transform(
        StreamTransformer<dynamic, Object>.fromHandlers(
          handleData: (raw, sink) {
            try {
              sink.add(decodeNotificationsChannelEvent(raw));
            } on DirectException catch (e, st) {
              sink.addError(e, st);
            }
          },
          handleError: (error, st, sink) => sink.addError(
            error is PlatformException ? nvMapPlatformException(error) : error,
            st,
          ),
        ),
      );

  Stream<NotificationsClickedEvent> get clicked => events.whereType<NotificationsClickedEvent>();

  Stream<NotificationsDismissedEvent> get dismissed => events.whereType<NotificationsDismissedEvent>();

  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged =>
      events.whereType<NotificationsPushTokenChangedEvent>();

  Stream<NotificationsPushReceivedEvent> get pushReceived =>
      events.whereType<NotificationsPushReceivedEvent>();
}

extension on Stream<Object> {
  Stream<T> whereType<T>() => where((event) => event is T).cast<T>();
}
