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
      const NotificationRequest(
        id: 'web-1',
        title: 'Build Finished',
        body: 'All suites passed.',
        subtitle: null,
        tag: 'ci',
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: <String>['Open'],
      ),
    );
    expect(mem.activeNotifications.length, 1);

    mem.simulateClick('web-1', actionIndex: 0);
    final events = mem.pollEventsSync();
    expect(events.length, 1);
    expect(events.single.kind, NotificationEventKind.clicked);
    expect(events.single.actionIndex, 0);

    expect(
      () => validateNotificationId('bad id with spaces'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(NvNotificationsPolicy.maxNotificationPendingEvents, greaterThan(0));
  });
}
