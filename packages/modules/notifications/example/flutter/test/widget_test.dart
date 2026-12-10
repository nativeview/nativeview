import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';
import 'package:notifications_showcase_flutter/main.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  const methodChannel = MethodChannel(nvNotificationsFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, null);
  });

  testWidgets('exercises FlutterNotificationsAdapter over MethodChannel end-to-end', (tester) async {
    var permission = NotificationPermission.notDetermined.rawValue;
    final active = <String, Map<Object?, Object?>>{};
    final pendingEvents = <Map<String, Object?>>[];

    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      switch (call.method) {
        case 'checkPermission':
          return permission;
        case 'requestPermission':
          permission = NotificationPermission.granted.rawValue;
          return permission;
        case 'scheduleOrShow':
          final args = call.arguments as Map<Object?, Object?>;
          active[args['id']! as String] = args;
          return null;
        case 'cancelNotification':
          final args = call.arguments as Map<Object?, Object?>;
          active.remove(args['id']! as String);
          return null;
        case 'cancelAll':
          active.clear();
          return null;
        case 'pollEvents':
          final out = List<Map<String, Object?>>.from(pendingEvents);
          pendingEvents.clear();
          return out;
        default:
          throw MissingPluginException('unknown ${call.method}');
      }
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS);
    final controller = NotificationsShowcaseController(adapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(NotificationsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.text('Permission: Not Determined'), findsOneWidget);

    // 1. Request permission -> Granted.
    await _scrollAndTap(tester, find.byKey(const Key('btn-request-permission')));
    expect(find.text('Permission: Granted'), findsOneWidget);

    // 2. Send notification using form defaults (includes 2 action buttons).
    await _scrollAndTap(tester, find.byKey(const Key('btn-send')));
    expect(active['notif-1']?['title'], 'Build Finished');
    expect(_actionField(active['notif-1'], 'id'), <Object?>['open', 'dismiss']);
    expect(_actionField(active['notif-1'], 'label'), <Object?>['Open', 'Dismiss']);
    expect(_actionField(active['notif-1'], 'foreground'), <Object?>[true, false]);
    expect(find.text('Active: 1'), findsOneWidget);
    // In Native Plugin mode, synthetic Click/Dismiss simulation buttons are not shown.
    expect(find.byKey(const Key('sim-click-notif-1')), findsNothing);
    expect(find.byKey(const Key('sim-dismiss-notif-1')), findsNothing);

    // 3. Post multi-action preset (4 actions = NvNotificationsPolicy.maxNotificationActions).
    await _scrollAndTap(tester, find.byKey(const Key('preset-actions')));
    expect(_actionField(active['notif-actions'], 'label'), <Object?>['Reply', 'Approve', 'Open Diff', 'Mute']);
    expect(_actionField(active['notif-actions'], 'id'), <Object?>['reply', 'approve', 'open-diff', 'mute']);
    expect(
      _actionField(active['notif-actions'], 'kind'),
      <Object?>[
        NotificationActionKind.textInput.rawValue,
        NotificationActionKind.button.rawValue,
        NotificationActionKind.button.rawValue,
        NotificationActionKind.button.rawValue,
      ],
    );
    expect(_actionField(active['notif-actions'], 'inputPlaceholder').first, 'Write a reply');
    expect(_actionField(active['notif-actions'], 'destructive').last, isTrue);
    expect(find.text('Active: 2'), findsOneWidget);

    // 4. Cancel single notification by ID button.
    await _scrollAndTap(tester, find.byKey(const Key('cancel-notif-1')));
    expect(active.containsKey('notif-1'), isFalse);
    expect(active.containsKey('notif-actions'), isTrue);
    expect(find.text('Active: 1'), findsOneWidget);

    // 5. Enqueue clicked (with actionIndex) & dismissed events and poll into live event log.
    pendingEvents.addAll(<Map<String, Object?>>[
      <String, Object?>{
        'kind': NotificationEventKind.clicked.rawValue,
        'id': 'notif-actions',
        'actionIndex': 1,
        'actionId': 'approve',
      },
      <String, Object?>{
        'kind': NotificationEventKind.dismissed.rawValue,
        'id': 'notif-1',
        'actionIndex': null,
      },
    ]);
    await _scrollAndTap(tester, find.byKey(const Key('btn-poll-events')));
    expect(find.text('Events: 2'), findsOneWidget);
    expect(find.text('#1 Clicked notif-actions (action approve)'), findsOneWidget);
    expect(find.text('#2 Dismissed notif-1'), findsOneWidget);
    expect(find.text('Active: 0'), findsOneWidget);

    // 6. Send preset then Cancel All.
    await _scrollAndTap(tester, find.byKey(const Key('preset-critical')));
    expect(active.containsKey('notif-critical'), isTrue);
    await _scrollAndTap(tester, find.byKey(const Key('btn-cancel-all')));
    expect(active, isEmpty);
    expect(find.text('Active: 0'), findsOneWidget);
  });

  testWidgets('policy validation rejects invalid/oversized payloads before channel calls', (tester) async {
    var channelCalls = 0;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      if (call.method == 'checkPermission') {
        return NotificationPermission.granted.rawValue;
      }
      channelCalls += 1;
      return null;
    });

    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.iOS);
    final controller = NotificationsShowcaseController(adapter: adapter);
    addTearDown(controller.dispose);

    await tester.pumpWidget(NotificationsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // Invalid ID with whitespace.
    await _scrollAndTap(tester, find.byKey(const Key('probe-invalid-id')));
    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(find.textContaining('must not contain whitespace'), findsOneWidget);

    // Oversized title (> NvNotificationsPolicy.maxNotificationTitleBytes).
    await _scrollAndTap(tester, find.byKey(const Key('probe-oversized-title')));
    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(
      find.textContaining('<=${NvNotificationsPolicy.maxNotificationTitleBytes} UTF-8 bytes'),
      findsOneWidget,
    );

    // Too many actions (> NvNotificationsPolicy.maxNotificationActions).
    await _scrollAndTap(tester, find.byKey(const Key('probe-too-many-actions')));
    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(
      find.textContaining('at most ${NvNotificationsPolicy.maxNotificationActions} entries'),
      findsOneWidget,
    );

    expect(channelCalls, 0);
  });

  testWidgets('delayed notification schedules, fires, and leaves zero pending timers on dispose',
      (tester) async {
    final memory = InMemoryNotificationsAdapter(initialPermission: NotificationPermission.granted);
    final controller = NotificationsShowcaseController(adapter: memory);
    var controllerDisposed = false;
    addTearDown(() {
      if (!controllerDisposed) {
        controller.dispose();
      }
    });

    await tester.pumpWidget(NotificationsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // Trigger 2-second delayed preset.
    await _scrollAndTap(tester, find.byKey(const Key('preset-delayed')));
    expect(find.text('Scheduled: 1'), findsOneWidget);
    expect(memory.activeNotifications, isEmpty);

    // Advance fake clock past 2 seconds -> notification delivers cleanly.
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(find.text('Scheduled: 0'), findsOneWidget);
    expect(find.text('Active: 1'), findsOneWidget);
    expect(memory.activeNotifications.single.id, 'notif-delayed');

    // Simulate click action #0 via UI button and confirm event log update.
    await _scrollAndTap(tester, find.byKey(const Key('sim-click-notif-delayed')));
    expect(find.text('Events: 1'), findsOneWidget);
    expect(find.text('#1 Clicked notif-delayed (action snooze)'), findsOneWidget);

    // Schedule another delayed notification and dispose widget tree -> no pending timer assertion.
    await _scrollAndTap(tester, find.byKey(const Key('preset-delayed')));
    expect(find.text('Scheduled: 1'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    controllerDisposed = true;
    controller.dispose();
  });

  testWidgets('driver mode toggle gates Click/Dismiss simulation and preset swaps dispose safely',
      (tester) async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, (call) async {
      if (call.method == 'checkPermission') {
        return NotificationPermission.granted.rawValue;
      }
      if (call.method == 'scheduleOrShow') {
        return null;
      }
      return null;
    });

    final controller = NotificationsShowcaseController(
      adapter: FlutterNotificationsAdapter(platformOverride: TargetPlatform.macOS),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(NotificationsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();

    // Native Plugin mode hides simulation buttons.
    await _scrollAndTap(tester, find.byKey(const Key('preset-actions')));
    expect(find.byKey(const Key('sim-click-notif-actions')), findsNothing);
    expect(find.byKey(const Key('sim-dismiss-notif-actions')), findsNothing);

    // Switch to In-Memory Simulator via the explicit mode toggle.
    await _scrollAndTap(tester, find.text('In-Memory Simulator'));
    expect(controller.driverMode, NotificationsDriverMode.inMemorySimulator);
    expect(controller.simulator, isNotNull);

    // Rapidly swap presets with 4 actions -> 0 actions -> 4 actions -> 0 actions to exercise deferred disposal.
    await _scrollAndTap(tester, find.byKey(const Key('preset-actions')));
    await _scrollAndTap(tester, find.byKey(const Key('preset-normal')));
    await _scrollAndTap(tester, find.byKey(const Key('preset-actions')));
    await _scrollAndTap(tester, find.byKey(const Key('preset-critical')));
    await tester.pumpAndSettle();

    // Simulation buttons now appear and actually record Click/Dismiss events.
    expect(find.byKey(const Key('sim-click-notif-actions')), findsOneWidget);
    expect(find.byKey(const Key('sim-dismiss-notif-normal')), findsOneWidget);
    await _scrollAndTap(tester, find.byKey(const Key('sim-click-notif-actions')));
    await _scrollAndTap(tester, find.byKey(const Key('sim-dismiss-notif-normal')));
    expect(find.text('#1 Clicked notif-actions (action reply)'), findsOneWidget);
    expect(find.text('#2 Dismissed notif-normal'), findsOneWidget);
  });
}

List<Object?> _actionField(Map<Object?, Object?>? request, String field) =>
    <Object?>[for (final a in request!['actions']! as List<Object?>) (a! as Map<Object?, Object?>)[field]];
