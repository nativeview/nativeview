import 'dart:async';

import 'package:nativeview_host/ffi.dart' show nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

import 'support.dart';

void main() {
  test('MemoryNotificationsHost + NotificationsClient lifecycle, FIFO overflow, and async cancel', () async {
    final host = MemoryNotificationsHost();
    final client = host.toClient();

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
      throwsStatus(ModStatus.permissionDenied),
    );

    // Request permission transitions to Granted.
    host.requestPermissionResult = NotificationPermission.granted;
    expect(await client.requestPermission(), NotificationPermission.granted);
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
    expect(host.cancelAllPackageCount, 0);

    client.cancelAllPackage();
    expect(host.cancelAllCount, 1);
    expect(host.cancelAllPackageCount, 1);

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
    host.cancel(99);
    await expectLater(host.requestPermission(nvSurfaceToken(), requestId: 99), throwsStatus(ModStatus.cancelled));

    // Mid-flight cancel rejects pending future and ignores late completion.
    final gate = Completer<NotificationPermission>();
    host.asyncRequestPermissionHook = (_) => gate.future;
    final inFlight = host.requestPermission(nvSurfaceToken(), requestId: 55);
    expect(host.pendingRequestCount, 1);
    host.cancel(55);
    expect(host.pendingRequestCount, 0);
    await expectLater(inFlight, throwsStatus(ModStatus.cancelled));
    gate.complete(NotificationPermission.provisional);
    await Future<void>.delayed(const Duration(milliseconds: 5));

    // Duplicate requestId supersedes the prior in-flight request.
    final gate2 = Completer<NotificationPermission>();
    host.asyncRequestPermissionHook = (_) => gate2.future;
    final first = host.requestPermission(nvSurfaceToken(), requestId: 56);
    final second = host.requestPermission(nvSurfaceToken(), requestId: 56);
    expect(host.pendingRequestCount, 1);
    gate2.complete(NotificationPermission.granted);
    await expectLater(first, throwsStatus(ModStatus.cancelled));
    expect(await second, NotificationPermission.granted);
    expect(host.pendingRequestCount, 0);
  });

  test('MemoryNotificationsHost reports foreground per activated action and kind', () {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = host.toClient();
    final req = notificationRequest(
      'fg-1',
      'New message',
      url: 'myapp://chat/1',
      actions: <NotificationAction>[
        notificationButton('open', 'Open'),
        notificationButton('archive', 'Archive', foreground: false),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
        notificationTextInput('compose', 'Compose', placeholder: 'Message', foreground: true),
      ],
    );
    for (final interact in <void Function()>[
      () => host.simulateClick('fg-1'),
      () => host.simulateClick('fg-1', actionIndex: 0),
      () => host.simulateClick('fg-1', actionIndex: 1),
      () => host.simulateReply('fg-1', 2, 'background reply'),
      () => host.simulateReply('fg-1', 3, 'foreground reply'),
      () => host.simulateDismiss('fg-1'),
    ]) {
      client.scheduleOrShow(req);
      interact();
    }
    // Untracked notification: the action cannot be resolved, so it defaults to foreground.
    host.simulateClick('gone', actionIndex: 1);
    final polled = client.pollEvents();
    expect(polled.map((e) => e.actionId), <String?>[null, 'open', 'archive', 'reply', 'compose', null, null]);
    expect(polled.map((e) => e.foreground), <bool>[true, true, false, false, true, false, true]);
  });

  test('MemoryNotificationsHost v2 scheduling, channels, badge, foreground policy, and push', () async {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = host.toClient();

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
    // `delaySeconds` is relative: no absolute fire time is invented for it.
    expect(pending.first.nextFireUnixMs, isNull);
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
    );
    expect(reg.transport, PushTransportKind.custom);
    expect(client.currentPushRegistration()?.token, 'memory-push-token-1');
    host.cancel(8);
    await expectLater(host.unregisterPush(nvSurfaceToken(), requestId: 8), throwsStatus(ModStatus.cancelled));
    expect(client.currentPushRegistration(), isNotNull);
    await client.unregisterPush();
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
      throwsInvalid,
    );
    expect(client.pollPushMessages().map((m) => m.id), <String>['push-1']);
    expect(client.pollPushMessages(), isEmpty);
    expect(host.pendingRequestCount, 0);
  });

  test('MemoryNotificationsHost live notifications capabilities and monotonic rev', () {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = host.toClient();

    final caps = client.capabilities();
    expect(caps.liveSurface, LiveSurfaceKind.userNotification);
    expect(caps.supportsLivePromoted, isTrue);
    expect(caps.supportsLiveProgress, isTrue);
    expect(caps.supportsLiveTimer, isTrue);

    client.scheduleOrShow(
      notificationRequest(
        'dl-1',
        'Downloading',
        live: liveNotification(
          rev: 2,
          compactLabel: '50%',
          progress: liveProgress(value: 0.5),
        ),
      ),
    );
    expect(host.activeNotifications.single.live?.rev, 2);

    // Stale rev < last_rev is ignored.
    client.scheduleOrShow(
      notificationRequest(
        'dl-1',
        'Stale',
        live: liveNotification(rev: 1, progress: liveProgress(value: 0.1)),
      ),
    );
    expect(host.activeNotifications.single.title, 'Downloading');
    expect(host.activeNotifications.single.live?.rev, 2);

    // Newer rev updates in place.
    client.scheduleOrShow(
      notificationRequest(
        'dl-1',
        'Done',
        live: liveNotification(
          phase: LivePhase.ended,
          rev: 3,
          compactLabel: '100%',
          progress: liveProgress(value: 1.0),
        ),
      ),
    );
    expect(host.activeNotifications.single.title, 'Done');
    expect(host.activeNotifications.single.live?.phase, LivePhase.ended);
    expect(host.activeNotifications.single.live?.rev, 3);
  });
}
