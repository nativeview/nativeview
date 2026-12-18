import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';

Future<void> main() async {
  final mem = InMemoryNotificationsAdapter(
    initialPermission: NotificationPermission.notDetermined,
    requestPermissionResult: NotificationPermission.granted,
  );
  mem.registerDefault();
  try {
    // #region quickstart
    final notifications = NotificationsClient();
    final permission = await notifications.requestPermission();
    if (permission == NotificationPermission.granted) {
      notifications.scheduleOrShow(notificationRequest(
        'sync-done',
        'Sync complete',
        body: 'All files are up to date.',
      ));
    }
    final delivered = notifications.listDelivered();
    // #endregion quickstart

    if (delivered.length != 1 || delivered.first != 'sync-done') {
      throw StateError('expected sync-done in delivered list: $delivered');
    }
    print('Dart NotificationsClient example passed: ${delivered.first}');
  } finally {
    NvServiceRegistry.clear();
  }
}
