# `nativeview_notifications_dart`

NativeView Direct-First Hybrid FFI Notifications host leaf for Dart and Flutter.

## Usage

```dart
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';

final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
final client = NotificationsClient(host);

client.scheduleOrShow(notificationRequest(
  'build-1',
  'Build Complete',
  body: 'All targets succeeded.',
  tag: 'builds',
  url: '/builds/1',
  actions: <NotificationAction>[
    notificationButton('open', 'Open'),
    notificationTextInput('reply', 'Reply', placeholder: 'Add a comment'),
  ],
));

// Clicks and inline replies arrive with the action id, url, and data of the notification.
for (final event in client.pollEvents()) {
  print('${event.kind} ${event.id} action=${event.actionId} reply=${event.replyText}');
}

// Query what the bound backend renders before using optional features.
final caps = client.capabilities();
if (caps.supportsChannels) {
  client.upsertChannel(notificationChannel('builds', 'Build results'));
}
```

## Documentation

See the [NativeView documentation](https://nativeview.github.io/nativeview) and [repository](https://github.com/nativeview/nativeview).
