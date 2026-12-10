// Runs the notifications plugin against the real OS on a device / simulator / desktop app:
//   flutter create --platforms=<platform> . && flutter test integration_test -d <device>
// On iOS the plugin pod needs iOS 16: set `platform :ios, '16.0'` in `ios/Podfile` and
// `IPHONEOS_DEPLOYMENT_TARGET = 16.0` in `ios/Runner.xcodeproj` after `flutter create`.
// Results depend on the OS permission state, so each step logs what the platform returned.
// `flutter test` installs over an existing app (keeping its grant) but uninstalls it afterwards, so
// a second iOS run starts at `notDetermined`. To cover the granted path, grant permission in the
// showcase (`flutter run`, "Request permission") first; `--no-uninstall` keeps it for later runs.
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('plugin round trip against the OS', (tester) async {
    final adapter = FlutterNotificationsAdapter();
    final caps = await adapter.capabilitiesAsync();
    expect(caps.supportsScheduling && caps.supportsActionButtons && caps.supportsInlineReply, isTrue);
    // Channels exist on Android 8+ only (`NotificationChannel`, API 26).
    if (!Platform.isAndroid) expect(caps.supportsChannels, isFalse);
    expect(caps.maxActions, NvNotificationsPolicy.maxNotificationActions);

    final permission = await adapter.checkPermissionAsync();
    debugPrint('notifications permission: $permission');

    if (caps.supportsChannels) {
      await adapter.upsertChannelAsync(notificationChannel('live', 'Live test'));
    } else {
      await expectLater(
        adapter.upsertChannelAsync(notificationChannel('live', 'Live test')),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.unsupported.code)),
      );
    }

    final request = notificationRequest(
      'live-1',
      'Live test',
      body: 'Scheduled an hour ahead',
      url: 'showcase://live',
      channelId: caps.supportsChannels ? 'live' : null,
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'v')],
      actions: <NotificationAction>[
        notificationButton('open', 'Open'),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
      ],
      trigger: const NotificationTrigger(
        kind: NotificationTriggerKind.delaySeconds,
        valueI64: 3600,
        hour: 0,
        minute: 0,
        weekday: 0,
        repeats: false,
        exact: false,
      ),
    );
    try {
      await adapter.scheduleOrShowAsync(request);
      expect((await adapter.listPendingAsync()).map((p) => p.id), contains('live-1'));
      await adapter.cancelNotificationAsync('live-1');
      expect((await adapter.listPendingAsync()).map((p) => p.id), isNot(contains('live-1')));
    } on DirectException catch (e) {
      debugPrint('scheduleOrShow: ${e.statusCode} ${e.message}');
      // Without authorization the OS refuses the request; any other status is a real failure.
      expect(e.statusCode, ModStatus.permissionDenied.code);
      expect(permission, isNot(NotificationPermission.granted));
    }

    await adapter.setForegroundPresentationAsync(foregroundPresentationAll);
    await adapter.cancelAllAsync();
    expect(await adapter.pollEventsAsync(), isA<List<NotificationEventRecord>>());
    expect(await adapter.pollPushMessagesAsync(), isA<List<PushMessageRecord>>());
    if (caps.supportsChannels) await adapter.deleteChannelAsync('live');
  });
}
