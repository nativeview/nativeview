/// Test doubles for the notifications Flutter plugin: a fake native side that decodes every
/// MethodChannel payload with the generated wire codec, runs it against
/// [InMemoryNotificationsAdapter], and wire-encodes the reply, exactly like the Android and
/// Darwin plugins do over their OS cores.
library;


import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';
import 'package:nativeview_notifications_flutter/testing.dart';

const MethodChannel hostChannel = MethodChannel(nvNotificationsFlutterChannelName);
const EventChannel eventsChannel = EventChannel(nvNotificationsFlutterEventsChannelName);

TestDefaultBinaryMessenger get messenger =>
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

Matcher throwsStatus(ModStatus status) =>
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', status.code));

T decodeExact<T>(Object? raw, T Function(WireReader reader) decode) {
  final reader = WireReader(raw! as Uint8List);
  final value = decode(reader);
  reader.requireEnd();
  return value;
}

Uint8List wire(void Function(WireWriter writer) encode) => encodeNotificationsWire(encode);

/// [InMemoryNotificationsChannel] installed on the test messenger.
final class FakeNativeHost extends InMemoryNotificationsChannel {
  FakeNativeHost({super.permission});

  void install() => messenger.setMockMethodCallHandler(hostChannel, handle);
}

/// Mock EventChannel side: captures the sink the adapter's stream subscribes with.
final class FakeEventSource {
  MockStreamHandlerEventSink? sink;
  int listens = 0;
  int cancels = 0;

  void install() => messenger.setMockStreamHandler(
        eventsChannel,
        MockStreamHandler.inline(
          onListen: (args, events) {
            listens++;
            sink = events;
          },
          onCancel: (args) {
            cancels++;
            sink = null;
          },
        ),
      );

  void send(String name, Object? payload) => sink!.success(<Object?>[name, payload]);
}

void uninstallFakes() {
  messenger.setMockMethodCallHandler(hostChannel, null);
  messenger.setMockStreamHandler(eventsChannel, null);
}
