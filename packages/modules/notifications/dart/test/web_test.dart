/// Web-safe test suite verifying `package:nativeview_notifications_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe notifications adapter validates requests, caps, and event queues', () async {
    final mem = InMemoryNotificationsAdapter();
    expect(mem.checkPermissionSync(), NotificationPermission.notDetermined);
    expect(await mem.requestPermissionAsync(), NotificationPermission.granted);

    mem.scheduleOrShowSync(
      notificationRequest(
        'web-1',
        'Build Finished',
        body: 'All suites passed.',
        tag: 'ci',
        url: '/builds/1',
        actions: <NotificationAction>[notificationButton('open', 'Open')],
      ),
    );
    expect(mem.activeNotifications.length, 1);

    mem.simulateClick('web-1', actionIndex: 0);
    final events = mem.pollEventsSync();
    expect(events.length, 1);
    expect(events.single.kind, NotificationEventKind.clicked);
    expect(events.single.actionIndex, 0);
    expect(events.single.actionId, 'open');
    expect(events.single.url, '/builds/1');
    expect(mem.capabilitiesSync().maxActions, NvNotificationsPolicy.maxNotificationActions);
    expect(const UnsupportedNotificationsAdapter().capabilitiesSync().supportsActionButtons, isFalse);

    expect(
      () => validateNotificationId('bad id with spaces'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => validateNotificationActionId('bad id'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(NvNotificationsPolicy.maxNotificationPendingEvents, greaterThan(0));
  });
}
