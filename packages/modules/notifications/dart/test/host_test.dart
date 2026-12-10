import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

typedef _CheckPermissionDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
);
typedef _RequestPermissionDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _ScheduleOrShowDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _CancelNotificationDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _CancelAllDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken);
typedef _PollEventsDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _CancelDart = void Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);

Matcher _throwsStatus(ModStatus status) =>
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', status.code));

final Matcher _throwsInvalid = _throwsStatus(ModStatus.invalidArg);

void main() {
  test('default DartNotificationsHost reports honest Unsupported when unbound', () async {
    final host = DartNotificationsHost();
    final surface = nvSurfaceToken();
    final req = notificationRequest('n-1', 'Title', body: 'Body');
    final unsupported = _throwsStatus(ModStatus.unsupported);

    final caps = host.capabilities(surface);
    expect(caps.supportsActionButtons, isFalse);
    expect(caps.maxActions, 0);
    expect(caps.pushTransport, PushTransportKind.none);

    expect(() => host.checkPermission(surface), unsupported);
    await expectLater(host.requestPermission(surface), unsupported);
    expect(() => host.scheduleOrShow(surface, req), unsupported);
    expect(() => host.cancelNotification(surface, 'n-1'), unsupported);
    expect(() => host.cancelAll(surface), unsupported);
    expect(() => host.listPending(surface), unsupported);
    expect(() => host.listDelivered(surface), unsupported);
    expect(() => host.upsertChannel(surface, notificationChannel('c', 'C')), unsupported);
    expect(() => host.deleteChannel(surface, 'c'), unsupported);
    expect(() => host.setBadgeCount(surface, 1), unsupported);
    expect(() => host.setForegroundPresentation(surface, foregroundPresentationAll), unsupported);
    await expectLater(host.registerPush(surface, pushRegisterConfig()), unsupported);
    await expectLater(host.unregisterPush(surface), unsupported);
    expect(() => host.currentPushRegistration(surface), unsupported);
    expect(() => host.pollEvents(surface), unsupported);
    expect(() => host.pollPushMessages(surface), unsupported);
    expect(host.pendingRequestCount, 0);
  });

  test('wire and binary codecs round-trip v2 requests and events', () {
    final req = notificationRequest(
      'deploy-42',
      'Deploy Complete 🚀',
      body: 'Line 1\nLine 2',
      subtitle: 'Production',
      tag: 'deploys',
      channelId: 'ops',
      urgency: NotificationUrgency.critical,
      silent: true,
      badge: 3,
      url: 'app://deploys/42',
      trigger: const NotificationTrigger(
        kind: NotificationTriggerKind.delaySeconds,
        valueI64: 90,
        hour: 0,
        minute: 0,
        weekday: 0,
        repeats: true,
        exact: false,
      ),
      actions: <NotificationAction>[
        notificationButton('open', 'Open'),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
      ],
      attachments: const <NotificationAttachment>[
        NotificationAttachment(
          uri: 'https://example.com/a.png',
          kind: NotificationAttachmentKind.image,
          mimeType: 'image/png',
        ),
      ],
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'build', value: '42')],
    );

    void expectSame(NotificationRequest got) {
      expect(got.id, req.id);
      expect(got.title, req.title);
      expect(got.body, req.body);
      expect(got.subtitle, req.subtitle);
      expect(got.tag, req.tag);
      expect(got.channelId, 'ops');
      expect(got.urgency, req.urgency);
      expect(got.silent, req.silent);
      expect(got.badge, 3);
      expect(got.url, 'app://deploys/42');
      expect(got.trigger?.kind, NotificationTriggerKind.delaySeconds);
      expect(got.trigger?.valueI64, 90);
      expect(got.trigger?.repeats, isTrue);
      expect(got.actions.map((a) => a.id), <String>['open', 'reply']);
      expect(got.actions[1].kind, NotificationActionKind.textInput);
      expect(got.actions[1].inputPlaceholder, 'Message');
      expect(got.actions[1].submitLabel, 'Send');
      expect(got.actions[0].foreground, isTrue);
      expect(got.attachments.single.mimeType, 'image/png');
      expect(got.data.single.value, '42');
    }

    final wireW = WireWriter();
    req.encodeWire(wireW);
    final wireR = WireReader(wireW.toBytes());
    expectSame(NotificationRequest.decodeWire(wireR));
    wireR.requireEnd();

    final binW = BinWriter();
    req.encodeBin(binW);
    expectSame(NotificationRequest.decodeBin(BinReader(binW.toBytes())));

    final rec = notificationEvent(
      NotificationEventKind.replied,
      'deploy-42',
      actionId: 'reply',
      actionIndex: 1,
      replyText: 'ship it',
      url: 'app://deploys/42',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'v')],
    );
    final recWireW = WireWriter();
    rec.encodeWire(recWireW);
    final recWireR = WireReader(recWireW.toBytes());
    final recFromWire = NotificationEventRecord.decodeWire(recWireR);
    recWireR.requireEnd();
    expect(recFromWire.kind, NotificationEventKind.replied);
    expect(recFromWire.actionId, 'reply');
    expect(recFromWire.actionIndex, 1);
    expect(recFromWire.replyText, 'ship it');
    expect(recFromWire.data.single.key, 'k');
    expect(recFromWire.isRemote, isFalse);

    final recBinW = BinWriter();
    rec.encodeBin(recBinW);
    final recFromBin = NotificationEventRecord.decodeBin(BinReader(recBinW.toBytes()));
    expect(recFromBin.id, 'deploy-42');
    expect(recFromBin.replyText, 'ship it');

    final clickedEv = NotificationsClickedEvent(event: rec);
    final decodedClick = NotificationsClickedEvent.decodeWire(clickedEv.encodeWire());
    expect(decodedClick.event.id, 'deploy-42');
    expect(decodedClick.event.actionId, 'reply');

    const dismissedEv = NotificationsDismissedEvent(id: 'deploy-42');
    expect(NotificationsDismissedEvent.decodeWire(dismissedEv.encodeWire()).id, 'deploy-42');

    expect(() => NotificationPermission.fromRaw(99), throwsArgumentError);
    expect(() => NotificationUrgency.fromRaw(99), throwsArgumentError);
    expect(() => NotificationEventKind.fromRaw(0), throwsArgumentError);
    expect(NotificationEventKind.fromRaw(3), NotificationEventKind.replied);
  });

  test('validation enforces every v2 policy cap and identifier rule', () {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = NotificationsClient(host);

    void expectInvalid(NotificationRequest req) =>
        expect(() => client.scheduleOrShow(req), _throwsInvalid, reason: req.id);

    NotificationRequest base({
      String id = 'ok-id',
      String title = 'Title',
      String body = 'Body',
      String? subtitle,
      String? tag,
      String? channelId,
      int? badge,
      String? url,
      NotificationTrigger? trigger,
      List<NotificationAction> actions = const <NotificationAction>[],
      List<NotificationAttachment> attachments = const <NotificationAttachment>[],
      List<NotificationDataEntry> data = const <NotificationDataEntry>[],
    }) =>
        notificationRequest(
          id,
          title,
          body: body,
          subtitle: subtitle,
          tag: tag,
          channelId: channelId,
          badge: badge,
          url: url,
          trigger: trigger,
          actions: actions,
          attachments: attachments,
          data: data,
        );

    NotificationTrigger trig(NotificationTriggerKind kind,
            {int value = 0, int hour = 0, int minute = 0, int weekday = 0, bool repeats = false}) =>
        NotificationTrigger(
          kind: kind,
          valueI64: value,
          hour: hour,
          minute: minute,
          weekday: weekday,
          repeats: repeats,
          exact: false,
        );

    // Identifiers.
    expectInvalid(base(id: ''));
    expectInvalid(base(id: 'a' * (NvNotificationsPolicy.maxNotificationIdBytes + 1)));
    expectInvalid(base(id: 'has space'));
    expectInvalid(base(id: 'bidi\u202Eid'));
    expectInvalid(base(id: 'zw\u200Bid'));
    expectInvalid(base(tag: ''));
    expectInvalid(base(tag: 'g' * (NvNotificationsPolicy.maxNotificationTagBytes + 1)));
    expectInvalid(base(channelId: 'c' * (NvNotificationsPolicy.maxNotificationChannelIdBytes + 1)));
    expectInvalid(base(channelId: 'bad channel'));

    // Text caps.
    expectInvalid(base(title: '   \u200B  '));
    expectInvalid(base(title: 't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1)));
    expectInvalid(base(body: 'Bad\u0000Body'));
    expectInvalid(base(body: 'b' * (NvNotificationsPolicy.maxNotificationBodyBytes + 1)));
    expectInvalid(base(subtitle: 's' * (NvNotificationsPolicy.maxNotificationSubtitleBytes + 1)));

    // Badge (u32), url, trigger.
    expectInvalid(base(badge: -1));
    expectInvalid(base(badge: 0x100000000));
    expectInvalid(base(url: ''));
    expectInvalid(base(url: 'javascript:alert(1)'));
    expectInvalid(base(url: 'DATA:text/html,x'));
    expectInvalid(base(url: 'app://x\u0007'));
    expectInvalid(base(url: '/${'u' * NvNotificationsPolicy.maxNotificationUrlBytes}'));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.delaySeconds)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.delaySeconds, value: 30, repeats: true)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.unixTimestampMs, value: 1, repeats: true)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.calendarDaily, hour: 24)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.calendarDaily, minute: 60)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.calendarWeekly, hour: 9)));
    expectInvalid(base(trigger: trig(NotificationTriggerKind.calendarWeekly, weekday: 8)));

    // Actions: count, ids, duplicates, labels, button vs text input fields.
    expectInvalid(base(
      actions: List<NotificationAction>.generate(
        NvNotificationsPolicy.maxNotificationActions + 1,
        (i) => notificationButton('a$i', 'Action $i'),
      ),
    ));
    expectInvalid(base(actions: <NotificationAction>[notificationButton('', 'Open')]));
    expectInvalid(base(actions: <NotificationAction>[notificationButton('has space', 'Open')]));
    expectInvalid(base(actions: <NotificationAction>[
      notificationButton('i' * (NvNotificationsPolicy.maxNotificationActionIdBytes + 1), 'Open'),
    ]));
    expectInvalid(base(actions: <NotificationAction>[
      notificationButton('dup', 'One'),
      notificationButton('dup', 'Two'),
    ]));
    expectInvalid(base(actions: <NotificationAction>[notificationButton('blank', ' \u200B ')]));
    expectInvalid(base(actions: <NotificationAction>[
      notificationButton('long', 'l' * (NvNotificationsPolicy.maxNotificationActionLabelBytes + 1)),
    ]));
    expectInvalid(base(actions: const <NotificationAction>[
      NotificationAction(
        id: 'btn',
        label: 'Open',
        kind: NotificationActionKind.button,
        destructive: false,
        foreground: true,
        inputPlaceholder: 'not allowed',
        submitLabel: null,
      ),
    ]));
    expectInvalid(base(actions: <NotificationAction>[
      notificationTextInput('r', 'Reply',
          placeholder: 'p' * (NvNotificationsPolicy.maxNotificationActionLabelBytes + 1)),
    ]));

    // Attachments and data.
    NotificationAttachment att(String uri, {String? mime}) =>
        NotificationAttachment(uri: uri, kind: NotificationAttachmentKind.image, mimeType: mime);
    expectInvalid(base(attachments: <NotificationAttachment>[att('http://insecure/a.png')]));
    expectInvalid(base(attachments: <NotificationAttachment>[att('data:image/png;base64,AA')]));
    expectInvalid(base(attachments: <NotificationAttachment>[att('file:///a.png', mime: '')]));
    expectInvalid(base(
      attachments: List<NotificationAttachment>.generate(
        NvNotificationsPolicy.maxNotificationAttachments + 1,
        (i) => att('file:///a$i.png'),
      ),
    ));
    expectInvalid(base(
      data: List<NotificationDataEntry>.generate(
        NvNotificationsPolicy.maxNotificationDataEntries + 1,
        (i) => NotificationDataEntry(key: 'k$i', value: 'v'),
      ),
    ));
    expectInvalid(base(data: const <NotificationDataEntry>[NotificationDataEntry(key: 'bad key', value: 'v')]));
    expectInvalid(base(data: <NotificationDataEntry>[
      NotificationDataEntry(key: 'k', value: 'v' * (NvNotificationsPolicy.maxNotificationDataValueBytes + 1)),
    ]));
    expect(host.deliveredHistory, isEmpty);

    // Boundary values are accepted.
    client.scheduleOrShow(base(
      id: 'boundary',
      badge: 0xFFFFFFFF,
      url: '/inbox',
      actions: List<NotificationAction>.generate(
        NvNotificationsPolicy.maxNotificationActions,
        (i) => notificationButton('a$i', 'Action $i'),
      ),
      attachments: <NotificationAttachment>[att('asset://img.png', mime: 'image/png')],
    ));
    expect(host.activeNotifications.single.actions.length, NvNotificationsPolicy.maxNotificationActions);

    // Control/Bidi sanitization & blank optional-text normalization.
    client.scheduleOrShow(base(
      id: 'clean-1',
      title: 'Hi\u0007\u202EWorld',
      body: 'Line1\n\tLine2\u0001',
      subtitle: '   \u200B  ',
      tag: 'grp-1',
      actions: <NotificationAction>[
        notificationButton('go', 'Go\u0008Now'),
        notificationTextInput('reply', 'Reply', placeholder: ' \u0007 ', submitLabel: 'Se\u202End'),
      ],
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'a\u0001b\nc')],
    ));
    final stored = host.activeNotifications.last;
    expect(stored.title, 'HiWorld');
    expect(stored.body, 'Line1\n\tLine2');
    expect(stored.subtitle, isNull);
    expect(stored.actions.map((a) => a.label), <String>['GoNow', 'Reply']);
    expect(stored.actions[1].inputPlaceholder, isNull);
    expect(stored.actions[1].submitLabel, 'Send');
    expect(stored.data.single.value, 'ab\nc');

    // simulateClick enforces actionIndex bounds [0, maxNotificationActions).
    expect(() => host.simulateClick('clean-1', actionIndex: -1), _throwsInvalid);
    expect(
      () => host.simulateClick('clean-1', actionIndex: NvNotificationsPolicy.maxNotificationActions),
      _throwsInvalid,
    );
    expect(
      () => host.simulateReply('clean-1', 1, 'r' * (NvNotificationsPolicy.maxNotificationReplyBytes + 1)),
      _throwsInvalid,
    );
    expect(() => client.cancelNotification(''), _throwsInvalid);

    // Channels, badge, and push config validation.
    expect(() => client.upsertChannel(notificationChannel('', 'Name')), _throwsInvalid);
    expect(() => client.upsertChannel(notificationChannel('c', ' ')), _throwsInvalid);
    expect(() => client.upsertChannel(notificationChannel('c', 'Name', groupId: 'bad group')), _throwsInvalid);
    expect(
      () => client.upsertChannel(notificationChannel(
        'c',
        'n' * (NvNotificationsPolicy.maxNotificationChannelNameBytes + 1),
      )),
      _throwsInvalid,
    );
    expect(() => client.deleteChannel('bad id'), _throwsInvalid);
    expect(() => client.setBadgeCount(-1), _throwsInvalid);
    expect(client.registerPush(pushRegisterConfig(vapidPublicKey: '')), _throwsInvalid);
    expect(
      client.registerPush(pushRegisterConfig(serviceWorkerPath: 'javascript:alert(1)')),
      _throwsInvalid,
    );
  });

  test('DartNotificationsHost.requestPermission guards completer when adapter cancels synchronously before throwing', () async {
    late final DartNotificationsHost host;
    final adapter = InMemoryNotificationsAdapter(
      asyncRequestPermissionHook: (_) {
        host.cancel(77);
        throw StateError('sync failure after cancel');
      },
    );
    host = DartNotificationsHost(adapter: adapter);
    await expectLater(
      host.requestPermission(nvSurfaceToken(), requestId: 77),
      _throwsStatus(ModStatus.cancelled),
    );
    expect(host.pendingRequestCount, 0);
  });

  test('MemoryNotificationsHost + NotificationsClient lifecycle, FIFO overflow, and async cancel', () async {
    final host = MemoryNotificationsHost();
    final client = NotificationsClient(host);

    expect(client.checkPermission(), NotificationPermission.notDetermined);
    final caps = client.capabilities();
    expect(caps.supportsInlineReply, isTrue);
    expect(caps.maxActions, NvNotificationsPolicy.maxNotificationActions);
    expect(caps.maxAttachments, NvNotificationsPolicy.maxNotificationAttachments);
    expect(caps.pushTransport, PushTransportKind.custom);

    // Denied permission blocks scheduleOrShow with PermissionDenied.
    host.permission = NotificationPermission.denied;
    expect(
      () => client.scheduleOrShow(notificationRequest('blocked', 'Blocked', body: 'No perm')),
      _throwsStatus(ModStatus.permissionDenied),
    );

    // Request permission transitions to Granted.
    host.requestPermissionResult = NotificationPermission.granted;
    expect(await client.requestPermission(requestId: 1), NotificationPermission.granted);
    expect(client.checkPermission(), NotificationPermission.granted);
    expect(host.pendingRequestCount, 0);

    // Schedule, replace same id, cancel one, cancel all.
    final req1 = notificationRequest(
      'n-1',
      'First',
      body: 'Body 1',
      subtitle: 'Sub',
      tag: 'grp',
      actions: <NotificationAction>[notificationButton('reply', 'Reply')],
    );
    final req1Updated = notificationRequest(
      'n-1',
      'Updated',
      body: 'Body 1b',
      tag: 'grp',
      urgency: NotificationUrgency.critical,
      silent: true,
      url: 'app://n/1',
      actions: <NotificationAction>[
        notificationButton('reply', 'Reply'),
        notificationButton('mute', 'Mute', destructive: true, foreground: false),
      ],
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'thread', value: 't-9')],
    );
    final req2 = notificationRequest('n-2', 'Second', body: 'Body 2', urgency: NotificationUrgency.low);

    client.scheduleOrShow(req1);
    client.scheduleOrShow(req1Updated);
    client.scheduleOrShow(req2);
    expect(host.activeNotifications.length, 2);
    expect(host.activeNotifications.first.title, 'Updated');
    expect(host.deliveredHistory.length, 3);
    expect(client.listDelivered(), <String>['n-1', 'n-2']);

    // Clicking an action carries action id, url, and data from the delivered request.
    host.simulateClick('n-1', actionIndex: 1);
    final clicked = client.pollEvents().single;
    expect(clicked.kind, NotificationEventKind.clicked);
    expect(clicked.actionId, 'mute');
    expect(clicked.actionIndex, 1);
    expect(clicked.url, 'app://n/1');
    expect(clicked.data.single.value, 't-9');
    expect(client.listDelivered(), <String>['n-2']);

    client.cancelNotification('n-2');
    expect(host.activeNotifications, isEmpty);
    expect(host.cancelledIds, <String>['n-2']);

    client.cancelAll();
    expect(host.cancelAllCount, 1);

    // Click/reply/dismiss events drain atomically in FIFO order; unknown ids carry no action id.
    host.simulateClick('ev-1');
    host.simulateClick('ev-2', actionIndex: 1);
    host.simulateReply('ev-3', 0, 'On\u0007 it');
    host.simulateDismiss('ev-4');
    final polled = client.pollEvents();
    expect(polled.map((e) => e.kind), <NotificationEventKind>[
      NotificationEventKind.clicked,
      NotificationEventKind.clicked,
      NotificationEventKind.replied,
      NotificationEventKind.dismissed,
    ]);
    expect(polled.map((e) => e.id), <String>['ev-1', 'ev-2', 'ev-3', 'ev-4']);
    expect(polled.map((e) => e.actionIndex), <int?>[null, 1, 0, null]);
    expect(polled.map((e) => e.actionId), everyElement(isNull));
    expect(polled[2].replyText, 'On it');
    expect(client.pollEvents(), isEmpty);

    // FIFO overflow eviction at NvNotificationsPolicy.maxNotificationPendingEvents.
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    const overflow = 7;
    for (var i = 0; i < cap + overflow; i++) {
      host.simulateDismiss('overflow-$i');
    }
    final drained = client.pollEvents();
    expect(drained.length, cap);
    expect(drained.first.id, 'overflow-$overflow');
    expect(drained.last.id, 'overflow-${cap + overflow - 1}');
    expect(client.pollEvents(), isEmpty);

    // Pre-arrival cancel tombstone rejects immediately.
    client.cancel(99);
    await expectLater(client.requestPermission(requestId: 99), _throwsStatus(ModStatus.cancelled));

    // Mid-flight cancel rejects pending future and ignores late completion.
    final gate = Completer<NotificationPermission>();
    host.asyncRequestPermissionHook = (_) => gate.future;
    final inFlight = client.requestPermission(requestId: 55);
    expect(host.pendingRequestCount, 1);
    client.cancel(55);
    expect(host.pendingRequestCount, 0);
    await expectLater(inFlight, _throwsStatus(ModStatus.cancelled));
    gate.complete(NotificationPermission.provisional);
    await Future<void>.delayed(const Duration(milliseconds: 5));

    // Duplicate requestId supersedes the prior in-flight request.
    final gate2 = Completer<NotificationPermission>();
    host.asyncRequestPermissionHook = (_) => gate2.future;
    final first = client.requestPermission(requestId: 56);
    final second = client.requestPermission(requestId: 56);
    expect(host.pendingRequestCount, 1);
    gate2.complete(NotificationPermission.granted);
    await expectLater(first, _throwsStatus(ModStatus.cancelled));
    expect(await second, NotificationPermission.granted);
    expect(host.pendingRequestCount, 0);
  });

  test('MemoryNotificationsHost v2 scheduling, channels, badge, foreground policy, and push', () async {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = NotificationsClient(host);

    NotificationTrigger delay(int seconds, {bool repeats = false}) => NotificationTrigger(
          kind: NotificationTriggerKind.delaySeconds,
          valueI64: seconds,
          hour: 0,
          minute: 0,
          weekday: 0,
          repeats: repeats,
          exact: false,
        );

    // Scheduled requests are pending (not delivered) until fired.
    client.scheduleOrShow(notificationRequest('later', 'Later', channelId: 'ops', trigger: delay(5)));
    client.scheduleOrShow(notificationRequest('daily', 'Daily', trigger: delay(120, repeats: true)));
    expect(client.listDelivered(), isEmpty);
    final pending = client.listPending();
    expect(pending.map((p) => p.id), <String>['later', 'daily']);
    expect(pending.first.channelId, 'ops');
    expect(pending.first.nextFireUnixMs, 5000);
    expect(pending.first.repeats, isFalse);
    expect(pending.last.repeats, isTrue);

    expect(host.simulateFirePending('later'), isTrue);
    expect(host.simulateFirePending('later'), isFalse);
    expect(host.simulateFirePending('daily'), isTrue);
    expect(client.listPending().map((p) => p.id), <String>['daily']);
    expect(client.listDelivered(), <String>['later', 'daily']);

    // Immediate re-show of a pending id removes it from pending.
    client.scheduleOrShow(notificationRequest('daily', 'Now'));
    expect(client.listPending(), isEmpty);
    client.cancelAll();

    // Pending list is bounded.
    for (var i = 0; i < NvNotificationsPolicy.maxNotificationPendingList + 3; i++) {
      client.scheduleOrShow(notificationRequest('p-$i', 'P', trigger: delay(10)));
    }
    final bounded = client.listPending();
    expect(bounded.length, NvNotificationsPolicy.maxNotificationPendingList);
    expect(bounded.first.id, 'p-3');
    client.cancelNotification('p-3');
    expect(client.listPending().first.id, 'p-4');

    // Channels upsert by id (sanitized) and delete.
    client.upsertChannel(notificationChannel('ops', 'Ops\u0007', description: ' '));
    client.upsertChannel(notificationChannel('ops', 'Operations', urgency: NotificationUrgency.critical));
    client.upsertChannel(notificationChannel('chat', 'Chat'));
    expect(host.channels.map((c) => c.name), <String>['Operations', 'Chat']);
    expect(host.channels.first.urgency, NotificationUrgency.critical);
    client.deleteChannel('ops');
    client.deleteChannel('missing');
    expect(host.channels.map((c) => c.id), <String>['chat']);

    // Badge: request badge and explicit set/clear.
    client.scheduleOrShow(notificationRequest('b', 'Badge', badge: 7));
    expect(host.badgeCount, 7);
    client.setBadgeCount(0);
    expect(host.badgeCount, isNull);
    client.setBadgeCount(2);
    client.setBadgeCount(null);
    expect(host.badgeCount, isNull);

    client.setForegroundPresentation(foregroundPresentationSuppressed);
    expect(host.foregroundPresentation.showBanner, isFalse);

    // Push registration lifecycle with requestId cancel.
    expect(client.currentPushRegistration(), isNull);
    final reg = await client.registerPush(
      pushRegisterConfig(vapidPublicKey: 'BKey', serviceWorkerPath: '/sw.js'),
      requestId: 7,
    );
    expect(reg.transport, PushTransportKind.custom);
    expect(client.currentPushRegistration()?.token, 'memory-push-token-1');
    client.cancel(8);
    await expectLater(client.unregisterPush(requestId: 8), _throwsStatus(ModStatus.cancelled));
    expect(client.currentPushRegistration(), isNotNull);
    await client.unregisterPush(requestId: 9);
    expect(client.currentPushRegistration(), isNull);

    // Push messages drain FIFO.
    host.simulatePushReceived(const PushMessageRecord(
      id: 'push-1',
      title: 'Hi',
      body: null,
      url: '/inbox',
      silent: false,
      data: <NotificationDataEntry>[],
      receivedUnixMs: 1,
    ));
    expect(
      () => host.simulatePushReceived(const PushMessageRecord(
        id: 'bad id',
        title: null,
        body: null,
        url: null,
        silent: true,
        data: <NotificationDataEntry>[],
        receivedUnixMs: 2,
      )),
      _throwsInvalid,
    );
    expect(client.pollPushMessages().map((m) => m.id), <String>['push-1']);
    expect(client.pollPushMessages(), isEmpty);
    expect(host.pendingRequestCount, 0);
  });

  test('NotificationsHostRegistration FFI thunks, async completion, cancel, and post-close suppression', () async {
    final host = MemoryNotificationsHost(
      initialPermission: NotificationPermission.notDetermined,
      requestPermissionResult: NotificationPermission.granted,
    );
    final reg = NotificationsHostRegistration(host);

    final doneCalls = <(int, int, Uint8List)>[];
    final doneCallable = ffi.NativeCallable<NvAsyncBytesDoneNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> _, int reqId, int status, ffi.Pointer<ffi.Uint8> ptr, int len) {
        final bytes = directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0);
        doneCalls.add((reqId, status, Uint8List.fromList(bytes)));
      },
    );

    try {
      final ops = reg.opsPointer.ref;
      expect(ops.header.abiVersion, nvDirectAbiVersion);
      expect(ops.header.interfaceId, NotificationsHostRegistration.serviceId);
      expect(Key64.fromInt(ops.header.schemaHash), NotificationsHostRegistration.schemaHash);

      final checkPermFn = ops.checkPermission.asFunction<_CheckPermissionDart>();
      final reqPermFn = ops.requestPermission.asFunction<_RequestPermissionDart>();
      final scheduleFn = ops.scheduleOrShow.asFunction<_ScheduleOrShowDart>();
      final cancelNotifFn = ops.cancelNotification.asFunction<_CancelNotificationDart>();
      final cancelAllFn = ops.cancelAll.asFunction<_CancelAllDart>();
      final pollFn = ops.pollEvents.asFunction<_PollEventsDart>();
      final cancelFn = ops.cancel.asFunction<_CancelDart>();
      final surface = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

      // 1. Sync checkPermission returns NotDetermined.
      HybridArena.using<void>((arena) {
        final outPerm = arena.allocBytes(1);
        expect(checkPermFn(ops.hostCtx, surface, outPerm), ModStatus.ok.code);
        expect(NotificationPermission.fromRaw(outPerm.value), NotificationPermission.notDetermined);
      });

      // 2. Async requestPermission completes via doneCallable with Granted (2).
      expect(reqPermFn(ops.hostCtx, surface, 101, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(doneCalls.length, 1);
      expect(doneCalls.single.$1, 101);
      expect(doneCalls.single.$2, ModStatus.ok.code);
      expect(NotificationPermission.fromRaw(doneCalls.single.$3.single), NotificationPermission.granted);

      // 3. Sync scheduleOrShow + cancelNotification + cancelAll + pollEvents via C-ABI pointers.
      final req = notificationRequest(
        'ffi-notif-1',
        'FFI Alert 🚀',
        body: 'Posted across dart:ffi',
        subtitle: 'Sub',
        tag: 'ffi',
        urgency: NotificationUrgency.critical,
        actions: <NotificationAction>[notificationButton('inspect', 'Inspect')],
      );
      HybridArena.using<void>((arena) {
        final w = WireWriter();
        req.encodeWire(w);
        final slice = arena.bufferSlice(w.toBytes());
        expect(scheduleFn(ops.hostCtx, surface, slice.ptr, slice.len), ModStatus.ok.code);
        expect(host.activeNotifications.length, 1);

        final idSlice = arena.strSlice('ffi-notif-1');
        expect(cancelNotifFn(ops.hostCtx, surface, idSlice.ptr, idSlice.len), ModStatus.ok.code);
        expect(host.activeNotifications, isEmpty);
        expect(cancelAllFn(ops.hostCtx, surface), ModStatus.ok.code);
      });

      host.simulateClick('ffi-notif-1', actionIndex: 0);
      final sink = DirectBytesSink();
      try {
        expect(pollFn(ops.hostCtx, surface, sink.nativeFunction, sink.context), ModStatus.ok.code);
        final r = WireReader(sink.bytes);
        final count = r.readU32();
        expect(count, 1);
        final ev = NotificationEventRecord.decodeWire(r);
        r.requireEnd();
        expect(ev.kind, NotificationEventKind.clicked);
        expect(ev.id, 'ffi-notif-1');
        expect(ev.actionIndex, 0);
        expect(ev.actionId, isNull, reason: 'notification was cancelled before the click');
      } finally {
        sink.close();
      }

      // 4. Async cancel via listener thunk cancels in-flight op and suppresses completion.
      final cancelGate = Completer<NotificationPermission>();
      host.asyncRequestPermissionHook = (_) => cancelGate.future;
      expect(reqPermFn(ops.hostCtx, surface, 102, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      expect(host.pendingRequestCount, 1);
      cancelFn(ops.hostCtx, surface, 102);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(host.pendingRequestCount, 0);
      cancelGate.complete(NotificationPermission.denied);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls.length, 1);

      // 5. Post-close completion is suppressed.
      final closeGate = Completer<NotificationPermission>();
      host.asyncRequestPermissionHook = (_) => closeGate.future;
      expect(reqPermFn(ops.hostCtx, surface, 103, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      reg.close();
      expect(reg.isClosed, isTrue);
      expect(host.pendingRequestCount, 0);
      closeGate.complete(NotificationPermission.granted);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls.length, 1);
      reg.close(); // idempotent
    } finally {
      reg.close();
      doneCallable.close();
    }
  });
}
