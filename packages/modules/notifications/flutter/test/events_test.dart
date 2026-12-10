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
      foreground: false,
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
    expect(clicked.single.event.foreground, isFalse, reason: 'background reply survives the wire');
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

  test('malformed events error only the stream they were addressed to', () async {
    final unroutable = <Object>[];
    adapter = FlutterNotificationsAdapter(
      platformOverride: TargetPlatform.macOS,
      onAsyncError: (e, _) => unroutable.add(e),
    );
    final dismissedErrors = <DirectException>[];
    final clickedErrors = <DirectException>[];
    final tokenErrors = <DirectException>[];
    final dismissed = <String>[];
    final subs = <StreamSubscription<Object>>[
      adapter.dismissed.listen((e) => dismissed.add(e.id), onError: (Object e) => dismissedErrors.add(e as DirectException)),
      adapter.clicked.listen((_) {}, onError: (Object e) => clickedErrors.add(e as DirectException)),
      adapter.pushTokenChanged.listen((_) {}, onError: (Object e) => tokenErrors.add(e as DirectException)),
    ];
    await pumpEventQueue();
    for (final bad in <Object?>[
      'not a list',
      <Object?>[7, 'x'],
      <Object?>['unknown', 'x'],
      <Object?>['clicked'],
      <Object?>[nvNotificationsEventClicked, 'not bytes'],
      <Object?>[
        nvNotificationsEventClicked,
        wire(notificationEvent(NotificationEventKind.dismissed, 'x', actionId: 'open').encodeWire),
      ],
      <Object?>[
        nvNotificationsEventClicked,
        wire(notificationEvent(NotificationEventKind.dismissed, 'x', foreground: true).encodeWire),
      ],
      <Object?>[
        nvNotificationsEventClicked,
        wire(notificationEvent(NotificationEventKind.clicked, 'x', foreground: false).encodeWire),
      ],
      <Object?>[nvNotificationsEventDismissed, 'bad id'],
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

    int codec(List<DirectException> errors) =>
        errors.where((e) => e.statusCode == ModStatus.codec.code).length;
    expect(codec(clickedErrors), 5);
    expect(codec(dismissedErrors), 1);
    expect(codec(tokenErrors), 1);
    expect(unroutable, hasLength(3), reason: 'events without a known name go to onAsyncError');
    for (final errors in [clickedErrors, dismissedErrors, tokenErrors]) {
      expect(errors.last.statusCode, ModStatus.ioError.code, reason: 'channel errors reach every stream');
    }
    expect(dismissed, <String>['still-open']);
    for (final sub in subs) {
      await sub.cancel();
    }
  });

  test('pushTokenChanged replays the retained registration to every new listener once', () async {
    final first = <String>[];
    final sub1 = adapter.pushTokenChanged.listen((e) => first.add(e.registration.token));
    await pumpEventQueue();
    source.send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire));
    await pumpEventQueue();
    expect(first, <String>['a1b2c3']);

    // A late listener gets the retained registration although the native side does not replay.
    final second = <String>[];
    final sub2 = adapter.pushTokenChanged.listen((e) => second.add(e.registration.token));
    await pumpEventQueue();
    expect(second, <String>['a1b2c3']);
    expect(source.listens, 1, reason: 'one native subscription shared by every listener');

    await sub1.cancel();
    await sub2.cancel();
    expect(source.cancels, 1);

    // Re-subscribing: the retained replay and the native replay of the same token arrive once.
    final third = <String>[];
    final sub3 = adapter.pushTokenChanged.listen((e) => third.add(e.registration.token));
    await pumpEventQueue();
    source.send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire));
    await pumpEventQueue();
    expect(third, <String>['a1b2c3']);
    await sub3.cancel();

    await adapter.unregisterPushAsync();
    final fourth = <String>[];
    final sub4 = adapter.pushTokenChanged.listen((e) => fourth.add(e.registration.token));
    await pumpEventQueue();
    expect(fourth, isEmpty, reason: 'unregisterPush clears the retained registration');
    await sub4.cancel();
  });

  test('a missing plugin switches the event streams to the fallback live events', () async {
    uninstallFakes();
    final memory = InMemoryNotificationsAdapter();
    adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS, fallback: memory);
    expect(await adapter.checkPermissionAsync(), NotificationPermission.notDetermined);
    final dismissed = <String>[];
    final sub = adapter.dismissed.listen((e) => dismissed.add(e.id));
    memory.simulateDismiss('fallback-1');
    await pumpEventQueue();
    expect(dismissed, <String>['fallback-1']);
    expect(source.listens, 0);
    await sub.cancel();
  });

  test('event streams are empty off the native platforms', () async {
    final web = FlutterNotificationsAdapter(platformOverride: TargetPlatform.windows);
    expect(await web.clicked.isEmpty, isTrue);
    expect(await web.pushTokenChanged.isEmpty, isTrue);
    expect(source.listens, 0);
  });
}
