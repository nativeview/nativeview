import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

import 'support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakeEventSource source;
  late FlutterNotificationsAdapter adapter;

  setUp(() {
    FakeNativeHost().install();
    source = FakeEventSource()..install();
    adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS);
  });
  tearDown(uninstallFakes);

  const registration = PushRegistration(
    transport: PushTransportKind.apns,
    token: 'a1b2c3',
    webPushP256dh: null,
    webPushAuth: null,
    sandbox: true,
  );

  test('decodes clicked, dismissed, pushTokenChanged, and pushReceived events', () async {
    final clicked = <NotificationsClickedEvent>[];
    final dismissed = <NotificationsDismissedEvent>[];
    final tokens = <NotificationsPushTokenChangedEvent>[];
    final pushes = <NotificationsPushReceivedEvent>[];
    final subs = <StreamSubscription<Object>>[
      adapter.clicked.listen(clicked.add),
      adapter.dismissed.listen(dismissed.add),
      adapter.pushTokenChanged.listen(tokens.add),
      adapter.pushReceived.listen(pushes.add),
    ];
    await pumpEventQueue();
    expect(source.listens, 1, reason: 'one native subscription shared by every typed stream');

    final reply = notificationEvent(
      NotificationEventKind.replied,
      'chat-1',
      actionId: 'reply',
      actionIndex: 1,
      replyText: 'On my way',
      url: 'myapp://chat/1',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'thread', value: '42')],
      isRemote: true,
    );
    source.send(nvNotificationsEventClicked, wire(reply.encodeWire));
    source.send(nvNotificationsEventDismissed, 'chat-2');
    source.send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire));
    source.send(
      nvNotificationsEventPushReceived,
      wire(const PushMessageRecord(
        id: 'push-1',
        title: 'Hi',
        body: 'There',
        url: null,
        silent: false,
        data: <NotificationDataEntry>[],
        receivedUnixMs: 7,
      ).encodeWire),
    );
    await pumpEventQueue();

    expect(clicked.single.event.replyText, 'On my way');
    expect(clicked.single.event.isRemote, isTrue);
    expect(clicked.single.event.data.single.value, '42');
    expect(dismissed.single.id, 'chat-2');
    expect(tokens.single.registration.token, 'a1b2c3');
    expect(adapter.currentPushRegistrationSync(), isNotNull, reason: 'token events refresh the cache');
    expect(pushes.single.message.receivedUnixMs, 7);

    for (final sub in subs) {
      await sub.cancel();
    }
    expect(source.cancels, 1, reason: 'native side unsubscribed after the last listener');
  });

  test('malformed events surface as codec stream errors without closing the stream', () async {
    final errors = <Object>[];
    final dismissed = <String>[];
    final sub = adapter.dismissed.listen((e) => dismissed.add(e.id), onError: errors.add);
    await pumpEventQueue();
    for (final bad in <Object?>[
      'not a list',
      <Object?>['clicked'],
      <Object?>[7, 'x'],
      <Object?>['unknown', 'x'],
      <Object?>[nvNotificationsEventClicked, 'not bytes'],
      <Object?>[nvNotificationsEventDismissed, 'bad id'],
      <Object?>[
        nvNotificationsEventClicked,
        wire(notificationEvent(NotificationEventKind.dismissed, 'x', actionId: 'open').encodeWire),
      ],
      <Object?>[nvNotificationsEventPushTokenChanged, wire(const PushRegistration(
        transport: PushTransportKind.apns,
        token: '',
        webPushP256dh: null,
        webPushAuth: null,
        sandbox: false,
      ).encodeWire)],
    ]) {
      source.sink!.success(bad);
    }
    source.sink!.error(code: 'NV_-7', message: 'io');
    source.send(nvNotificationsEventDismissed, 'still-open');
    await pumpEventQueue();
    expect(errors, hasLength(9));
    expect(errors.take(8), everyElement(isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.codec.code)));
    expect((errors.last as DirectException).statusCode, ModStatus.ioError.code);
    expect(dismissed, <String>['still-open']);
    await sub.cancel();
  });

  test('event streams are empty off the native platforms', () async {
    final web = FlutterNotificationsAdapter(platformOverride: TargetPlatform.windows);
    expect(await web.clicked.isEmpty, isTrue);
    expect(await web.pushTokenChanged.isEmpty, isTrue);
    expect(source.listens, 0);
  });
}
