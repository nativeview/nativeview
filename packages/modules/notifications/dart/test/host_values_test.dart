import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

import 'support.dart';

void main() {
  group('validateNotificationEvent', () {
    const data = <NotificationDataEntry>[
      NotificationDataEntry(key: 'thread', value: 'line1\nline2')
    ];

    test('accepts every well-formed kind', () {
      validateNotificationEvent(notificationEvent(
        NotificationEventKind.clicked,
        'chat-1',
        actionId: 'open',
        actionIndex: NvNotificationsPolicy.maxNotificationActions - 1,
        url: 'myapp://chat/1',
        data: data,
        isRemote: true,
      ));
      validateNotificationEvent(notificationEvent(
        NotificationEventKind.replied,
        'chat-1',
        actionId: 'reply',
        actionIndex: 1,
        replyText: 'multi\nline',
      ));
      validateNotificationEvent(
          notificationEvent(NotificationEventKind.replied, 'chat-1', replyText: ''));
      validateNotificationEvent(notificationEvent(NotificationEventKind.dismissed, 'chat-1'));
      // Background actions and replies are well-formed (`foreground: false`).
      validateNotificationEvent(notificationEvent(
        NotificationEventKind.replied,
        'chat-1',
        actionId: 'reply',
        actionIndex: 0,
        replyText: 'later',
        foreground: false,
      ));
      validateNotificationEvent(
          notificationEvent(NotificationEventKind.clicked, 'chat-1', actionId: 'open'));
      // Background action buttons (by id, by index, or both) are not body clicks.
      validateNotificationEvent(notificationEvent(
          NotificationEventKind.clicked, 'chat-1', actionId: 'archive', foreground: false));
      validateNotificationEvent(
          notificationEvent(NotificationEventKind.clicked, 'chat-1', actionIndex: 2, foreground: false));
      validateNotificationEvent(notificationEvent(NotificationEventKind.clicked, 'chat-1', foreground: true));
    });

    test('rejects malformed fields and fields the kind never carries', () {
      for (final bad in <NotificationEventRecord>[
        notificationEvent(NotificationEventKind.clicked, 'has space'),
        notificationEvent(NotificationEventKind.clicked, ''),
        notificationEvent(NotificationEventKind.clicked, 'ok', actionId: 'bad id'),
        notificationEvent(NotificationEventKind.clicked, 'ok', actionIndex: -1),
        notificationEvent(
          NotificationEventKind.clicked,
          'ok',
          actionIndex: NvNotificationsPolicy.maxNotificationActions,
        ),
        notificationEvent(NotificationEventKind.clicked, 'ok', replyText: 'not a reply'),
        notificationEvent(NotificationEventKind.replied, 'ok', replyText: 'nul\u0000'),
        notificationEvent(
          NotificationEventKind.replied,
          'ok',
          replyText: 'r' * (NvNotificationsPolicy.maxNotificationReplyBytes + 1),
        ),
        notificationEvent(NotificationEventKind.clicked, 'ok', url: 'javascript:alert(1)'),
        notificationEvent(NotificationEventKind.clicked, 'ok', url: ' myapp://x'),
        notificationEvent(NotificationEventKind.dismissed, 'ok', actionId: 'open'),
        notificationEvent(NotificationEventKind.dismissed, 'ok', actionIndex: 0),
        notificationEvent(NotificationEventKind.dismissed, 'ok', url: 'myapp://x'),
        notificationEvent(NotificationEventKind.dismissed, 'ok', data: data),
        notificationEvent(NotificationEventKind.dismissed, 'ok', foreground: true),
        // A body click (no action id or index) always opens the app.
        notificationEvent(NotificationEventKind.clicked, 'ok', foreground: false),
        notificationEvent(NotificationEventKind.clicked, 'ok', url: 'myapp://x', foreground: false),
        notificationEvent(
          NotificationEventKind.clicked,
          'ok',
          data: const <NotificationDataEntry>[NotificationDataEntry(key: 'bad key', value: 'v')],
        ),
        notificationEvent(
          NotificationEventKind.clicked,
          'ok',
          data: List<NotificationDataEntry>.generate(
            NvNotificationsPolicy.maxNotificationDataEntries + 1,
            (i) => NotificationDataEntry(key: 'k$i', value: 'v'),
          ),
        ),
      ]) {
        expect(() => validateNotificationEvent(bad), throwsInvalid, reason: '$bad');
      }
    });
  });

  test('validatePushRegistration bounds tokens and Web Push keys', () {
    PushRegistration reg(String token, {String? p256dh, String? auth}) => PushRegistration(
          transport: PushTransportKind.webPush,
          token: token,
          webPushP256dh: p256dh,
          webPushAuth: auth,
          sandbox: false,
        );
    validatePushRegistration(reg('a1b2c3'));
    validatePushRegistration(reg('https://push.example/ep/1', p256dh: 'BPx-key', auth: 'auth_1'));
    for (final bad in <PushRegistration>[
      reg(''),
      reg('   '),
      reg('tok\u0000en'),
      reg('tok\u202Een'),
      reg('t' * (NvNotificationsPolicy.maxNotificationPushTokenBytes + 1)),
      reg('ok', p256dh: ''),
      reg('ok', auth: '\u200B'),
      reg('lone \uD800'),
    ]) {
      expect(() => validatePushRegistration(bad), throwsInvalid, reason: bad.token);
    }
  });

  test('validatePendingNotification checks id, title, and channel', () {
    PendingNotificationInfo info({String id = 'p-1', String title = 'T', String? channelId, int? next}) =>
        PendingNotificationInfo(
          id: id,
          title: title,
          channelId: channelId,
          nextFireUnixMs: next,
          repeats: false,
        );
    validatePendingNotification(info(channelId: 'orders'));
    validatePendingNotification(info(next: 0));
    validatePendingNotification(info(next: 1 << 62));
    expect(() => validatePendingNotification(info(next: -1)), throwsInvalid);
    validatePendingNotification(info(title: ''));
    expect(() => validatePendingNotification(info(id: 'bad id')), throwsInvalid);
    expect(() => validatePendingNotification(info(channelId: 'bad channel')), throwsInvalid);
    expect(
      () => validatePendingNotification(
        info(title: 't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1)),
      ),
      throwsInvalid,
    );
  });

  test('sanitizeNotificationChannel keeps name and description single-line like validate.rs', () {
    final clean = sanitizeNotificationChannel(notificationChannel(
      'orders',
      'Orders\u202E\n',
      description: 'Order\tupdates\u0007\nfor you',
      groupId: 'shop',
    ));
    expect(clean.name, 'Orders');
    expect(clean.description, 'Orderupdatesfor you');
    expect(clean.groupId, 'shop');
    expect(
        sanitizeNotificationChannel(notificationChannel('x', 'X', description: ' \u0007 '))
            .description,
        isNull);
    for (final bad in <NotificationChannelSpec>[
      notificationChannel('bad id', 'X'),
      notificationChannel('x', ' \u200B '),
      notificationChannel('x', 'n' * (NvNotificationsPolicy.maxNotificationChannelNameBytes + 1)),
      notificationChannel('x', 'X', description: 'nul\u0000'),
      notificationChannel(
        'x',
        'X',
        description: 'd' * (NvNotificationsPolicy.maxNotificationChannelDescBytes + 1),
      ),
      notificationChannel('x', 'X', groupId: 'bad group'),
    ]) {
      expect(() => sanitizeNotificationChannel(bad), throwsInvalid, reason: bad.name);
    }
  });

  test('triggers reject u8 fields that cannot be encoded', () {
    NotificationTrigger trig({int hour = 9, int minute = 0, int weekday = 1}) => NotificationTrigger(
          kind: NotificationTriggerKind.delaySeconds,
          valueI64: 60,
          hour: hour,
          minute: minute,
          weekday: weekday,
          repeats: false,
          exact: false,
        );
    validateNotificationTrigger(trig());
    validateNotificationTrigger(trig(hour: 255, minute: 255, weekday: 255));
    for (final bad in <NotificationTrigger>[
      trig(hour: 256),
      trig(minute: -1),
      trig(weekday: 1 << 20),
    ]) {
      expect(() => validateNotificationTrigger(bad), throwsInvalid);
    }
  });

  test('memory push token rotation validates the registration', () {
    final memory = InMemoryNotificationsAdapter();
    PushRegistration reg(String token) => PushRegistration(
          transport: PushTransportKind.custom,
          token: token,
          webPushP256dh: null,
          webPushAuth: null,
          sandbox: false,
        );
    memory.simulatePushTokenRotation(reg('tok-2'));
    expect(memory.currentPushRegistrationSync()?.token, 'tok-2');
    expect(() => memory.simulatePushTokenRotation(reg('')), throwsInvalid);
    expect(memory.currentPushRegistrationSync()?.token, 'tok-2');
  });
}
