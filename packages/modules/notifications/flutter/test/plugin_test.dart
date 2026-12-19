import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/ffi.dart';

import 'support.dart';

NotificationRequest _chat(String id, {NotificationTrigger? trigger, String? channelId}) =>
    notificationRequest(
      id,
      'Chat\u202E message',
      body: 'Hi\u0007 there\nsecond line',
      subtitle: '  ',
      tag: 'chats',
      channelId: channelId,
      urgency: NotificationUrgency.critical,
      silent: true,
      badge: 3,
      url: 'myapp://chat/$id',
      trigger: trigger,
      actions: <NotificationAction>[
        notificationButton('like', 'Like', foreground: false),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
      ],
      attachments: const <NotificationAttachment>[
        NotificationAttachment(uri: 'file:///tmp/a.png', kind: NotificationAttachmentKind.image, mimeType: 'image/png'),
      ],
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'thread', value: '42')],
    );

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakeNativeHost native;
  late FlutterNotificationsAdapter adapter;

  setUp(() {
    native = FakeNativeHost()..install();
    adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.android);
  });
  tearDown(uninstallFakes);

  test('every v2 method round-trips through the wire codec', () async {
    final caps = await adapter.capabilitiesAsync();
    expect(caps.supportsInlineReply && caps.supportsChannels && caps.supportsRemotePush, isTrue);
    expect(caps.maxActions, NvNotificationsPolicy.maxNotificationActions);
    expect(await adapter.checkPermissionAsync(), NotificationPermission.granted);
    expect(await adapter.requestPermissionAsync(), NotificationPermission.granted);

    await adapter.upsertChannelAsync(notificationChannel('orders', 'Orders\n', description: 'Order\tupdates'));
    expect(native.memory.channels.single.name, 'Orders');
    expect(native.memory.channels.single.description, 'Orderupdates');

    await adapter.scheduleOrShowAsync(_chat('chat-1', channelId: 'orders'));
    final sent = native.memory.activeNotifications.single;
    expect(sent.title, 'Chat message', reason: 'sanitized before encoding');
    expect(sent.body, 'Hi there\nsecond line');
    expect(sent.subtitle, isNull, reason: 'blank subtitle normalized');
    expect(sent.actions.map((a) => a.id), <String>['like', 'reply']);
    expect(sent.actions[1].kind, NotificationActionKind.textInput);
    expect(sent.attachments.single.mimeType, 'image/png');
    expect(sent.data.single.value, '42');
    expect(sent.url, 'myapp://chat/chat-1');
    expect(native.memory.badgeCount, 3);

    final daily = NotificationTrigger(
      kind: NotificationTriggerKind.calendarWeekly,
      valueI64: 0,
      hour: 9,
      minute: 30,
      weekday: 1,
      repeats: true,
      exact: true,
    );
    await adapter.scheduleOrShowAsync(_chat('weekly', trigger: daily));
    final at = DateTime.now().millisecondsSinceEpoch + 60000;
    await adapter.scheduleOrShowAsync(_chat(
      'at',
      trigger: NotificationTrigger(
        kind: NotificationTriggerKind.unixTimestampMs,
        valueI64: at,
        hour: 0,
        minute: 0,
        weekday: 0,
        repeats: false,
        exact: false,
      ),
    ));
    final pending = await adapter.listPendingAsync();
    expect(pending.map((p) => p.id), <String>['weekly', 'at']);
    expect(pending.first.repeats, isTrue);
    expect(pending.last.nextFireUnixMs, at);
    expect(native.memory.pendingNotifications.first.trigger!.exact, isTrue);
    expect(await adapter.listDeliveredAsync(), <String>['chat-1']);

    await adapter.setBadgeCountAsync(0xFFFFFFFF);
    expect(native.memory.badgeCount, 0xFFFFFFFF);
    await adapter.setBadgeCountAsync(null);
    expect(native.memory.badgeCount, isNull);
    await adapter.setForegroundPresentationAsync(foregroundPresentationSuppressed);
    expect(native.memory.foregroundPresentation.showBanner, isFalse);
    expect(native.memory.foregroundPresentation.addToList, isFalse);

    final reg = await adapter.registerPushAsync(pushRegisterConfig(requestProvisional: true));
    expect(reg.token, 'memory-push-token-1');
    expect(adapter.currentPushRegistrationSync(), reg, reason: 'cache updated by registerPush');
    expect((await adapter.currentPushRegistrationAsync())?.token, reg.token);
    await adapter.unregisterPushAsync();
    expect(await adapter.currentPushRegistrationAsync(), isNull);

    native.memory.simulateReply('chat-1', 1, 'On my\u202E way');
    final events = await adapter.pollEventsAsync();
    expect(events.single.kind, NotificationEventKind.replied);
    expect(events.single.actionId, 'reply');
    expect(events.single.replyText, 'On my way');
    expect(events.single.url, 'myapp://chat/chat-1');
    expect(events.single.data.single.key, 'thread');

    native.memory.simulatePushReceived(const PushMessageRecord(
      id: 'push-1',
      title: 'Hello',
      body: null,
      url: 'myapp://inbox',
      silent: true,
      data: <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'v')],
      receivedUnixMs: 99,
    ));
    final pushes = await adapter.pollPushMessagesAsync();
    expect(pushes.single.url, 'myapp://inbox');
    expect(pushes.single.receivedUnixMs, 99);
    expect(await adapter.pollPushMessagesAsync(), isEmpty);

    await adapter.cancelNotificationAsync('weekly');
    await adapter.deleteChannelAsync('orders');
    await adapter.cancelAllAsync();
    await adapter.cancelAllPackageAsync();
    expect(native.memory.cancelAllCount, 1);
    expect(native.memory.cancelAllPackageCount, 1);
    expect(native.memory.pendingNotifications, isEmpty);
    expect(native.memory.channels, isEmpty);
    expect(native.methods.toSet(), containsAll(<String>[
      'capabilities', 'checkPermission', 'requestPermission', 'scheduleOrShow', 'cancelNotification',
      'cancelAll', 'cancelAllPackage', 'listPending', 'listDelivered', 'upsertChannel', 'deleteChannel', 'setBadgeCount',
      'setForegroundPresentation', 'registerPush', 'unregisterPush', 'currentPushRegistration',
      'pollEvents', 'pollPushMessages',
    ]));
  });

  test('arguments are validated before any channel call', () async {
    final rejections = <Future<void> Function()>[
      () => adapter.scheduleOrShowAsync(notificationRequest('bad id', 'T')),
      () => adapter.scheduleOrShowAsync(notificationRequest('ok', ' \u200B ')),
      () => adapter.scheduleOrShowAsync(notificationRequest('ok', 'T', url: 'javascript:alert(1)')),
      () => adapter.scheduleOrShowAsync(notificationRequest('ok', 'T', actions: List.generate(
            NvNotificationsPolicy.maxNotificationActions + 1,
            (i) => notificationButton('a$i', 'A$i'),
          ))),
      () => adapter.cancelNotificationAsync(''),
      () => adapter.upsertChannelAsync(notificationChannel('x', 'X', description: 'nul\u0000')),
      () => adapter.deleteChannelAsync('bad channel'),
      () => adapter.setBadgeCountAsync(-1),
      () => adapter.setBadgeCountAsync(0x100000000),
      () => adapter.registerPushAsync(pushRegisterConfig(serviceWorkerPath: ' javascript:x')),
    ];
    for (final call in rejections) {
      await expectLater(call(), throwsStatus(ModStatus.invalidArg));
    }
    expect(() => adapter.scheduleOrShowSync(notificationRequest('bad id', 'T')), throwsStatus(ModStatus.invalidArg));
    expect(() => adapter.upsertChannelSync(notificationChannel('x', '')), throwsStatus(ModStatus.invalidArg));
    expect(native.calls, isEmpty);
  });

  test('native errors and malformed replies map to DirectException', () async {
    native.memory.permission = NotificationPermission.denied;
    await expectLater(adapter.scheduleOrShowAsync(_chat('c')), throwsStatus(ModStatus.permissionDenied));

    final corrupt = <String, Object?>{
      'capabilities': Uint8List.fromList(<int>[1, 2]),
      'checkPermission': 9,
      'listPending': <Object?>['not bytes'],
      'listDelivered': <Object?>['bad id'],
      'currentPushRegistration': wire(const PushRegistration(
        transport: PushTransportKind.apns,
        token: '',
        webPushP256dh: null,
        webPushAuth: null,
        sandbox: false,
      ).encodeWire),
      'pollEvents': <Object?>[
        wire(notificationEvent(NotificationEventKind.dismissed, 'x', url: 'myapp://x').encodeWire),
      ],
      'pollPushMessages': List<Object?>.filled(NvNotificationsPolicy.maxNotificationPendingEvents + 1, null),
    };
    corrupt.forEach((method, reply) => native.overrides[method] = (_) => reply);
    await expectLater(adapter.capabilitiesAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.checkPermissionAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.listPendingAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.listDeliveredAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.currentPushRegistrationAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.pollEventsAsync(), throwsStatus(ModStatus.codec));
    await expectLater(adapter.pollPushMessagesAsync(), throwsStatus(ModStatus.codec));

    final capsBytes = wire(native.memory.capabilitiesSync().encodeWire);
    native.overrides['capabilities'] = (_) => Uint8List.fromList(<int>[...capsBytes, 0]);
    await expectLater(adapter.capabilitiesAsync(), throwsStatus(ModStatus.codec), reason: 'trailing byte');
    native.overrides['setBadgeCount'] = (_) => throw PlatformException(code: 'NV_-2', message: 'no badge');
    await expectLater(adapter.setBadgeCountAsync(1), throwsStatus(ModStatus.unsupported));
  });

  test('sync methods serve caches, dispatch writes in the background, and report async errors', () async {
    final errors = <Object>[];
    adapter = FlutterNotificationsAdapter(
      platformOverride: TargetPlatform.iOS,
      onAsyncError: (e, _) => errors.add(e),
    );
    expect(adapter.capabilitiesSync().supportsScheduling, isFalse, reason: 'unprimed');
    await adapter.primeCache();
    expect(adapter.capabilitiesSync().supportsScheduling, isTrue);
    expect(adapter.checkPermissionSync(), NotificationPermission.granted);

    adapter.scheduleOrShowSync(_chat('s-1'));
    adapter.upsertChannelSync(notificationChannel('ops', 'Ops'));
    adapter.setBadgeCountSync(5);
    adapter.setForegroundPresentationSync(foregroundPresentationAll);
    expect(adapter.listDeliveredSync(), isEmpty, reason: 'stale until refreshed');
    await adapter.flushPending();
    expect(adapter.listDeliveredSync(), <String>['s-1']);
    expect(native.memory.channels.single.id, 'ops');
    expect(native.memory.badgeCount, 5);

    adapter.deleteChannelSync('ops');
    adapter.cancelNotificationSync('s-1');
    adapter.cancelAllSync();
    native.memory.permission = NotificationPermission.denied;
    adapter.scheduleOrShowSync(_chat('s-2'));
    await adapter.flushPending();
    expect(native.memory.channels, isEmpty);
    expect(errors.single, isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.permissionDenied.code));
  });

  test('unsupported platforms and a missing plugin delegate to the fallback adapter', () async {
    final memory = InMemoryNotificationsAdapter(initialPermission: NotificationPermission.granted);
    final linux = FlutterNotificationsAdapter(fallback: memory, platformOverride: TargetPlatform.linux);
    final host = DartNotificationsHost(adapter: linux);
    final client = host.toClient();
    client.scheduleOrShow(_chat('l-1'));
    client.upsertChannel(notificationChannel('ops', 'Ops'));
    expect(client.listDelivered(), <String>['l-1']);
    expect(client.capabilities().supportsChannels, isTrue);
    expect(await client.registerPush(pushRegisterConfig()), isA<PushRegistration>());
    expect(native.calls, isEmpty);
    final dismissed = <String>[];
    final sub = linux.dismissed.listen((e) => dismissed.add(e.id));
    memory.simulateDismiss('l-1');
    await pumpEventQueue();
    expect(dismissed, <String>['l-1'], reason: 'live events come from the fallback');
    await sub.cancel();

    messenger.setMockMethodCallHandler(hostChannel, null);
    final missing = createFlutterNotificationsHost(fallback: memory, platformOverride: TargetPlatform.android);
    final adapter2 = missing.adapter as FlutterNotificationsAdapter;
    expect(await adapter2.checkPermissionAsync(), NotificationPermission.granted);
    adapter2.setBadgeCountSync(4);
    expect(memory.badgeCount, 4, reason: 'latched fallback runs synchronously');
    expect(adapter2.listPendingSync(), isEmpty);
  });

  test('a sync poll followed by an async poll delivers each record once in FIFO order', () async {
    for (final id in <String>['e-1', 'e-2']) {
      await adapter.scheduleOrShowAsync(_chat(id));
    }
    native.memory.simulateClick('e-1', actionIndex: 0);
    expect(adapter.pollEventsSync(), isEmpty, reason: 'first sync poll only starts the fetch');
    native.memory.simulateDismiss('e-2');
    final drained = await adapter.pollEventsAsync();
    expect(drained.map((e) => e.id), <String>['e-1', 'e-2']);
    expect(drained.first.actionId, 'like');
    expect(adapter.pollEventsSync(), isEmpty);
    await adapter.flushPending();
    expect(adapter.pollEventsSync(), isEmpty);

    native.memory.simulatePushReceived(const PushMessageRecord(
      id: 'p-1', title: null, body: null, url: null, silent: true,
      data: <NotificationDataEntry>[], receivedUnixMs: 1,
    ));
    expect(adapter.pollPushMessagesSync(), isEmpty);
    await adapter.flushPending();
    expect(adapter.pollPushMessagesSync().single.id, 'p-1');
    unawaited(adapter.flushPending());
  });

  test('an async poll returns every record behind a full sync buffer (no truncation)', () async {
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    for (var i = 0; i < cap; i++) {
      await adapter.scheduleOrShowAsync(notificationRequest('n-$i', 'N'));
      native.memory.simulateDismiss('n-$i');
    }
    expect(adapter.pollEventsSync(), isEmpty);
    await adapter.flushPending(); // buffers `cap` records
    for (var i = 0; i < 5; i++) {
      await adapter.scheduleOrShowAsync(notificationRequest('m-$i', 'M'));
      native.memory.simulateDismiss('m-$i');
    }
    final all = await adapter.pollEventsAsync();
    expect(all, hasLength(cap + 5));
    expect(all.first.id, 'n-0');
    expect(all.last.id, 'm-4');
  });

  test('NvNotificationsFlutterPlugin.registerWith wires zero-arg NotificationsClient()', () async {
    NvServiceRegistry.clear();
    addTearDown(NvServiceRegistry.clear);
    NvServiceRegistry.restoreDefaults();
    NvNotificationsFlutterPlugin.registerWith();
    final client = NotificationsClient();
    expect(client.capabilities().maxActions, isNonNegative);
    final sub = client.dismissed.listen((_) {});
    await sub.cancel();
  });
}
