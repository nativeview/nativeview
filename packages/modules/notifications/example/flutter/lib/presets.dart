import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

/// Channel the showcase creates for its notifications (Android `NotificationChannel`).
const String kShowcaseChannelId = 'showcase-updates';

/// One-tap notification payloads covering the v2 request surface.
final class NotificationShowcasePreset {
  const NotificationShowcasePreset({required this.keyName, required this.label, required this.request});

  final String keyName;
  final String label;
  final NotificationRequest request;
}

NotificationTrigger delayTrigger(int seconds) => NotificationTrigger(
      kind: NotificationTriggerKind.delaySeconds,
      valueI64: seconds,
      hour: 0,
      minute: 0,
      weekday: 0,
      repeats: false,
      exact: false,
    );

/// Like / Open / inline Reply action set used by the chat presets.
final List<NotificationAction> kChatActions = <NotificationAction>[
  notificationButton('like', 'Like', foreground: false),
  notificationButton('open', 'Open'),
  notificationTextInput('reply', 'Reply', placeholder: 'Write a reply'),
];

final List<NotificationShowcasePreset> kNotificationShowcasePresets = <NotificationShowcasePreset>[
  NotificationShowcasePreset(
    keyName: 'preset-chat',
    label: 'Chat + reply',
    request: notificationRequest(
      'chat-alex',
      'Alex',
      body: 'Are we still on for 6pm?',
      subtitle: 'Messages',
      tag: 'chat',
      url: 'showcase://chat/alex',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'thread', value: 'alex')],
      actions: kChatActions,
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-order',
    label: 'Order (deep link)',
    request: notificationRequest(
      'order-1042',
      'Order shipped',
      body: 'Order #1042 is on its way.',
      url: 'showcase://orders/1042',
      badge: 1,
      data: const <NotificationDataEntry>[
        NotificationDataEntry(key: 'order', value: '1042'),
        NotificationDataEntry(key: 'carrier', value: 'DHL'),
      ],
      actions: <NotificationAction>[notificationButton('track', 'Track')],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-reminder',
    label: 'Reminder in 10s',
    request: notificationRequest(
      'reminder-standup',
      'Standup',
      body: 'Daily standup starts now.',
      urgency: NotificationUrgency.critical,
      trigger: delayTrigger(10),
      actions: <NotificationAction>[
        notificationButton('snooze', 'Snooze', foreground: false),
        notificationButton('dismiss', 'Dismiss', destructive: true, foreground: false),
      ],
    ),
  ),
  NotificationShowcasePreset(
    keyName: 'preset-silent',
    label: 'Silent sync',
    request: notificationRequest(
      'sync-done',
      'Sync finished',
      body: '14 records synced in the background.',
      urgency: NotificationUrgency.low,
      silent: true,
    ),
  ),
];

String permissionLabel(NotificationPermission permission) => switch (permission) {
      NotificationPermission.notDetermined => 'Not Determined',
      NotificationPermission.denied => 'Denied',
      NotificationPermission.granted => 'Granted',
      NotificationPermission.provisional => 'Provisional',
    };

String urgencyLabel(NotificationUrgency urgency) => switch (urgency) {
      NotificationUrgency.low => 'Low',
      NotificationUrgency.normal => 'Normal',
      NotificationUrgency.critical => 'Critical',
    };

String transportLabel(PushTransportKind transport) => switch (transport) {
      PushTransportKind.none => 'none',
      PushTransportKind.apns => 'APNs',
      PushTransportKind.fcm => 'FCM',
      PushTransportKind.webPush => 'Web Push',
      PushTransportKind.wns => 'WNS',
      PushTransportKind.unifiedPush => 'UnifiedPush',
      PushTransportKind.custom => 'custom',
    };

/// Capability flags shown as chips (label, supported).
List<(String, bool)> capabilityFlags(NotificationsCapabilities caps) => <(String, bool)>[
      ('Scheduling', caps.supportsScheduling),
      ('Repeating', caps.supportsRepeatingSchedule),
      ('Actions', caps.supportsActionButtons),
      ('Inline reply', caps.supportsInlineReply),
      ('Channels', caps.supportsChannels),
      ('Attachments', caps.supportsAttachments),
      ('Badge', caps.supportsAppBadge),
      ('Remote push', caps.supportsRemotePush),
      ('Foreground policy', caps.supportsForegroundPolicy),
    ];
