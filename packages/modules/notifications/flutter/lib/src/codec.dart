/// Channel codec for the notifications Flutter plugin: every spec struct crosses the
/// MethodChannel / EventChannel as its generated positional wire encoding (`encodeWire` /
/// `decodeWire`), and every decoded host value is re-checked against the shared Dart policy.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

/// Encodes one spec value with its generated `encodeWire`.
Uint8List encodeNotificationsWire(void Function(WireWriter writer) encode) {
  final writer = WireWriter();
  encode(writer);
  return writer.toBytes();
}

DirectException _codecError(String what, Object detail) =>
    DirectException(ModStatus.codec.code, '$what: $detail');

/// Decodes one channel payload with its generated `decodeWire`, requiring the whole buffer to be
/// consumed and the decoded value to pass [validate]. Malformed bytes, unknown enum
/// discriminants, and policy violations all surface as [ModStatus.codec].
T decodeNotificationsWire<T>(
  Object? raw,
  T Function(WireReader reader) decode,
  String what, {
  void Function(T value)? validate,
}) {
  if (raw is! Uint8List) {
    throw _codecError(what, 'expected wire bytes, got ${raw.runtimeType}');
  }
  final T value;
  try {
    final reader = WireReader(raw);
    value = decode(reader);
    reader.requireEnd();
  } on WireCodecException catch (e) {
    throw _codecError(what, e.message);
  } on ArgumentError catch (e) {
    throw _codecError(what, '${e.message ?? e}');
  }
  if (validate != null) {
    try {
      validate(value);
    } on DirectException catch (e) {
      throw _codecError(what, e.message);
    }
  }
  return value;
}

/// Decodes a channel list of wire payloads (at most [maxItems]) in order.
List<T> decodeNotificationsWireList<T>(
  Object? raw,
  T Function(WireReader reader) decode,
  String what, {
  required int maxItems,
  void Function(T value)? validate,
}) {
  if (raw == null) return List<T>.empty();
  if (raw is! List<Object?>) {
    throw _codecError(what, 'expected a list, got ${raw.runtimeType}');
  }
  if (raw.length > maxItems) {
    throw _codecError(what, '${raw.length} items exceed the $maxItems cap');
  }
  return List<T>.unmodifiable(
    raw.map((item) => decodeNotificationsWire(item, decode, what, validate: validate)),
  );
}

/// Decodes the host's `listDelivered` id list.
List<String> decodeNotificationIds(Object? raw) {
  if (raw == null) return const <String>[];
  if (raw is! List<Object?>) {
    throw _codecError('listDelivered', 'expected a list, got ${raw.runtimeType}');
  }
  const cap = NvNotificationsPolicy.maxNotificationPendingList;
  if (raw.length > cap) throw _codecError('listDelivered', '${raw.length} ids exceed the $cap cap');
  return List<String>.unmodifiable(
    raw.map((id) {
      if (id is! String) throw _codecError('listDelivered', 'non-string id');
      try {
        validateNotificationId(id);
      } on DirectException catch (e) {
        throw _codecError('listDelivered', e.message);
      }
      return id;
    }),
  );
}

/// Decodes a raw `NotificationPermission` discriminant returned by the host.
NotificationPermission decodeNotificationPermission(Object? raw, String what) {
  if (raw is! int) throw _codecError(what, 'non-integer permission');
  try {
    return NotificationPermission.fromRaw(raw);
  } on ArgumentError {
    throw _codecError(what, 'invalid permission $raw');
  }
}

/// Name of the `clicked` push event on the events channel.
const String nvNotificationsEventClicked = 'clicked';

/// Name of the `dismissed` push event on the events channel.
const String nvNotificationsEventDismissed = 'dismissed';

/// Name of the retained `pushTokenChanged` push event on the events channel.
const String nvNotificationsEventPushTokenChanged = 'pushTokenChanged';

/// Name of the `pushReceived` push event on the events channel.
const String nvNotificationsEventPushReceived = 'pushReceived';
