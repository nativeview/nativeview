import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

import 'support.dart';

void main() {
  test('validation enforces every v2 policy cap and identifier rule', () {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = NotificationsClient(host);

    void expectInvalid(NotificationRequest req) =>
        expect(() => client.scheduleOrShow(req), throwsInvalid, reason: req.id);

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
    expect(() => host.simulateClick('clean-1', actionIndex: -1), throwsInvalid);
    expect(
      () => host.simulateClick('clean-1', actionIndex: NvNotificationsPolicy.maxNotificationActions),
      throwsInvalid,
    );
    expect(
      () => host.simulateReply('clean-1', 1, 'r' * (NvNotificationsPolicy.maxNotificationReplyBytes + 1)),
      throwsInvalid,
    );
    expect(() => client.cancelNotification(''), throwsInvalid);

    // Channels, badge, and push config validation.
    expect(() => client.upsertChannel(notificationChannel('', 'Name')), throwsInvalid);
    expect(() => client.upsertChannel(notificationChannel('c', ' ')), throwsInvalid);
    expect(() => client.upsertChannel(notificationChannel('c', 'Name', groupId: 'bad group')), throwsInvalid);
    expect(
      () => client.upsertChannel(notificationChannel(
        'c',
        'n' * (NvNotificationsPolicy.maxNotificationChannelNameBytes + 1),
      )),
      throwsInvalid,
    );
    expect(() => client.deleteChannel('bad id'), throwsInvalid);
    expect(() => client.setBadgeCount(-1), throwsInvalid);
    expect(client.registerPush(pushRegisterConfig(vapidPublicKey: '')), throwsInvalid);
    expect(
      client.registerPush(pushRegisterConfig(serviceWorkerPath: 'javascript:alert(1)')),
      throwsInvalid,
    );
  });

  test('calendar triggers reject negative hour and minute', () {
    NotificationTrigger calendar(NotificationTriggerKind kind, int hour, int minute) =>
        NotificationTrigger(
          kind: kind,
          valueI64: 0,
          hour: hour,
          minute: minute,
          weekday: 1,
          repeats: true,
          exact: false,
        );
    for (final kind in const [
      NotificationTriggerKind.calendarDaily,
      NotificationTriggerKind.calendarWeekly,
    ]) {
      validateNotificationTrigger(calendar(kind, 0, 0));
      validateNotificationTrigger(calendar(kind, 23, 59));
      expect(() => validateNotificationTrigger(calendar(kind, -1, 0)), throwsInvalid);
      expect(() => validateNotificationTrigger(calendar(kind, 0, -1)), throwsInvalid);
      expect(() => validateNotificationTrigger(calendar(kind, 24, 0)), throwsInvalid);
      expect(() => validateNotificationTrigger(calendar(kind, 0, 60)), throwsInvalid);
    }
  });

  test('unpaired UTF-16 surrogates are rejected instead of becoming U+FFFD', () {
    const loneHigh = 'a\uD83Db';
    const loneLow = 'a\uDE80b';
    const trailingHigh = 'ab\uD83D';
    const pair = 'a\u{1F680}b';
    for (final bad in const [loneHigh, loneLow, trailingHigh]) {
      expect(() => validateNotificationId(bad), throwsInvalid, reason: bad);
      expect(() => validateNotificationChannelId(bad), throwsInvalid, reason: bad);
      expect(() => validateNotificationReply(bad), throwsInvalid, reason: bad);
      expect(() => validateNotificationUrl('/x$bad'), throwsInvalid, reason: bad);
      expect(
        () => validateNotificationData([NotificationDataEntry(key: 'k', value: bad)]),
        throwsInvalid,
        reason: bad,
      );
      expect(
        () => validateNotificationRequest(notificationRequest('ok', 'Title $bad')),
        throwsInvalid,
        reason: bad,
      );
      expect(
        () => validateNotificationRequest(notificationRequest('ok', 'Title', body: bad)),
        throwsInvalid,
        reason: bad,
      );
    }
    validateNotificationId(pair);
    validateNotificationReply(pair);
    // A surrogate pair counts as 4 UTF-8 bytes: 32 rockets = 128 bytes fits, 33 do not.
    validateNotificationId('\u{1F680}' * 32);
    expect(() => validateNotificationId('\u{1F680}' * 33), throwsInvalid);
  });

  test('URIs reject forbidden schemes hidden behind leading or trailing whitespace', () {
    for (final bad in const [
      ' javascript:alert(1)',
      ' data:text/html,<script>alert(1)</script>',
      '\u00A0vbscript:foo',
      '\u3000javascript:alert(1)',
      'JavaScript:alert(1)',
      '/path ',
      '/path\u00A0',
      '   ',
    ]) {
      expect(() => validateNotificationUrl(bad), throwsInvalid, reason: bad);
      expect(
        () => validatePushRegisterConfig(pushRegisterConfig(serviceWorkerPath: bad)),
        throwsInvalid,
        reason: bad,
      );
    }
    validateNotificationUrl('/inbox/42');
    validateNotificationUrl('https://example.com/a b');
    validatePushRegisterConfig(pushRegisterConfig(serviceWorkerPath: '/nv-notifications-sw.js'));
  });

  test('attachments require an allowed scheme with a non-empty host or path', () {
    NotificationAttachment att(String uri, {String? mime}) =>
        NotificationAttachment(uri: uri, kind: NotificationAttachmentKind.image, mimeType: mime);
    for (final ok in const [
      'file:///tmp/a.png',
      'asset://images/a.png',
      'https://cdn.example.com',
      'https://cdn.example.com/a.png',
    ]) {
      validateNotificationAttachment(att(ok));
    }
    for (final bad in const [
      'https://',
      'https:///a.png',
      'https://?q=1',
      'file://',
      'file:///',
      'asset://',
      'http://insecure.example/a.png',
      ' https://cdn.example.com/a.png',
      'data:image/png;base64,AAAA',
    ]) {
      expect(() => validateNotificationAttachment(att(bad)), throwsInvalid, reason: bad);
    }
    expect(() => validateNotificationAttachment(att('file:///a.png', mime: '   ')), throwsInvalid);
    expect(
      () => validateNotificationAttachment(
        att('file:///a.png', mime: 'm' * (NvNotificationsPolicy.maxNotificationMimeTypeBytes + 1)),
      ),
      throwsInvalid,
    );
  });

  test('push messages validate title and body caps', () {
    PushMessageRecord msg({String? title, String? body}) => PushMessageRecord(
          id: 'push-1',
          title: title,
          body: body,
          url: null,
          silent: false,
          data: const <NotificationDataEntry>[],
          receivedUnixMs: 1,
        );
    validatePushMessage(msg(title: 'Hi', body: 'There'));
    expect(
      () => validatePushMessage(
        msg(title: 't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1)),
      ),
      throwsInvalid,
    );
    expect(
      () => validatePushMessage(
        msg(body: 'b' * (NvNotificationsPolicy.maxNotificationBodyBytes + 1)),
      ),
      throwsInvalid,
    );
    expect(() => validatePushMessage(msg(title: 'a\u0000b')), throwsInvalid);
    expect(() => validatePushMessage(msg(body: 'lone \uD83D')), throwsInvalid);
  });

  test('live notifications validate rev, progress bounds, compact label, and state bytes', () {
    validateLiveNotification(
      liveNotification(
        rev: 1,
        compactLabel: '65%',
        kind: 'download',
        progress: liveProgress(value: 0.65),
      ),
    );
    expect(() => validateLiveNotification(liveNotification(rev: -1)), throwsInvalid);
    expect(
      () => validateLiveNotification(liveNotification(progress: liveProgress(value: 1.5))),
      throwsInvalid,
    );
    expect(
      () => validateLiveNotification(liveNotification(progress: liveProgress(value: double.nan))),
      throwsInvalid,
    );
    expect(
      () => validateLiveNotification(
        liveNotification(
          compactLabel: 'x' * (NvNotificationsPolicy.maxNotificationLiveCompactLabelBytes + 1),
        ),
      ),
      throwsInvalid,
    );
  });
}
