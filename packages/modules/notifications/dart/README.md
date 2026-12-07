# `nativeview_notifications_dart`

NativeView Direct-First Hybrid FFI Notifications host leaf for Dart and Flutter.

## Usage

```dart
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';

final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
final client = NotificationsClient(host);

client.scheduleOrShow(const NotificationRequest(
  id: 'build-1',
  title: 'Build Complete',
  body: 'All targets succeeded.',
  subtitle: null,
  tag: 'builds',
  urgency: NotificationUrgency.normal,
  silent: false,
  actionLabels: <String>['Open'],
));
```

## Documentation

See the [NativeView documentation](https://nativeview.github.io/nativeview) and [repository](https://github.com/nativeview/nativeview).
