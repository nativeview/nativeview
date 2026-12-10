import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';
import 'package:nativeview_notifications_flutter/testing.dart';
import 'package:notifications_showcase_flutter/main.dart';

const _host = MethodChannel(nvNotificationsFlutterChannelName);
const _events = EventChannel(nvNotificationsFlutterEventsChannelName);

TestDefaultBinaryMessenger get _messenger => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

Finder _textContaining(String text) => find.byWidgetPredicate(
      (w) => (w is Text && (w.data ?? '').contains(text)) || (w is SelectableText && (w.data ?? '').contains(text)),
    );

void main() {
  late InMemoryNotificationsChannel native;
  MockStreamHandlerEventSink? eventSink;

  setUp(() {
    native = InMemoryNotificationsChannel(permission: NotificationPermission.notDetermined);
    _messenger.setMockMethodCallHandler(_host, native.handle);
    _messenger.setMockStreamHandler(
      _events,
      MockStreamHandler.inline(
        onListen: (_, sink) {
          eventSink = sink;
        },
        onCancel: (_) {
          eventSink = null;
        },
      ),
    );
  });
  tearDown(() {
    _messenger.setMockMethodCallHandler(_host, null);
    _messenger.setMockStreamHandler(_events, null);
  });

  Future<NotificationsShowcaseController> pumpApp(WidgetTester tester, {NotificationsDriverMode? mode}) async {
    tester.view.physicalSize = const Size(1200, 2400);
    addTearDown(tester.view.resetPhysicalSize);
    final controller = NotificationsShowcaseController(
      native: FlutterNotificationsAdapter(platformOverride: TargetPlatform.android),
      initialMode: mode ?? NotificationsDriverMode.nativePlugin,
    );
    addTearDown(controller.dispose);
    await tester.pumpWidget(NotificationsShowcaseApp(controller: controller));
    await tester.pumpAndSettle();
    expect(controller.lastError, isNull);
    return controller;
  }

  testWidgets('native plugin flow: capabilities, permission, send, schedule, settings, push, events', (tester) async {
    await pumpApp(tester);
    expect(find.text('Permission: Not Determined'), findsOneWidget);
    expect(find.text('Up to 4 actions, 4 attachments · push transport: custom'), findsOneWidget);

    await _tap(tester, find.byKey(const Key('btn-request-permission')));
    expect(find.text('Permission: Granted'), findsOneWidget);

    // Compose with deep link + metadata + inline reply, on the showcase channel.
    await _tap(tester, find.byKey(const Key('btn-create-channel')));
    expect(native.memory.channels.single.id, kShowcaseChannelId);
    await _tap(tester, find.byKey(const Key('switch-channel')));
    await _tap(tester, find.byKey(const Key('btn-send')));
    final sent = native.memory.activeNotifications.single;
    expect(sent.url, 'showcase://builds/1');
    expect(sent.channelId, kShowcaseChannelId);
    expect(sent.data.map((e) => '${e.key}=${e.value}'), <String>['build=1', 'branch=main']);
    expect(sent.actions.map((a) => a.id), <String>['like', 'open', 'reply']);
    expect(find.byKey(const Key('delivered-notif-1')), findsOneWidget);

    // A preset with a real OS trigger shows up in listPending.
    await _tap(tester, find.byKey(const Key('preset-reminder')));
    expect(native.memory.pendingNotifications.single.trigger!.valueI64, 10);
    expect(find.byKey(const Key('pending-reminder-standup')), findsOneWidget);
    await _tap(tester, find.byKey(const Key('cancel-reminder-standup')));
    expect(native.memory.pendingNotifications, isEmpty);

    // Badge, foreground presentation, push registration.
    await _tap(tester, find.byKey(const Key('btn-badge-5')));
    expect(native.memory.badgeCount, 5);
    expect(find.text('Badge: 5'), findsOneWidget);
    await _tap(tester, find.byKey(const Key('fg-banner')));
    expect(native.memory.foregroundPresentation.showBanner, isFalse);
    expect(native.memory.foregroundPresentation.playSound, isTrue);
    await _tap(tester, find.byKey(const Key('btn-register-push')));
    expect(find.text('Push: custom memory-push-token-1'), findsOneWidget);

    // An inline reply arrives: the clicked stream event triggers a drain into the log.
    native.memory.simulateReply('notif-1', 2, 'On my way');
    eventSink!.success(<Object?>['clicked', encodeNotificationsWire(notificationEvent(
      NotificationEventKind.replied,
      'notif-1',
    ).encodeWire)]);
    // EventChannel messages from the mock stream handler arrive outside the fake-async zone.
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await tester.pumpAndSettle();
    expect(
      _textContaining('Replied notif-1 · action reply (#2) · reply "On my way" · url showcase://builds/1 · '
          'data build=1, branch=main · background'),
      findsOneWidget,
    );

    // Policy probes are rejected client-side.
    await _tap(tester, find.byKey(const Key('probe-script-url')));
    expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
    expect(_textContaining('Error (-4)'), findsOneWidget);
  });

  testWidgets('in-memory simulator drives taps, replies, dismissals, and pushes', (tester) async {
    final controller = await pumpApp(tester, mode: NotificationsDriverMode.inMemorySimulator);
    controller.memory.permission = NotificationPermission.granted;
    await _tap(tester, find.byKey(const Key('preset-chat')));
    expect(find.byKey(const Key('delivered-chat-alex')), findsOneWidget);
    await _tap(tester, find.byKey(const Key('sim-click-chat-alex')));
    // `like` is a background action: the log marks it so taps that stay put are visible.
    expect(
        _textContaining('Clicked chat-alex · action like (#0) · url showcase://chat/alex · data thread=alex · '
            'background'),
        findsOneWidget);

    await _tap(tester, find.byKey(const Key('preset-chat')));
    await _tap(tester, find.byKey(const Key('sim-reply-chat-alex')));
    expect(_textContaining('reply "Sounds good"'), findsOneWidget);

    await _tap(tester, find.byKey(const Key('sim-push')));
    expect(_textContaining('Push push-1 · title "Inbox" · url showcase://inbox · data unread=2'), findsOneWidget);
    // The app keeps its native event subscriptions in simulator mode; their one-time plugin probe
    // (`capabilities`) is the only native call.
    expect(native.methods, everyElement('capabilities'), reason: 'simulator actions never reach the plugin');
  });

  testWidgets('presets sync the composer and the simulator fires pending items', (tester) async {
    final controller = await pumpApp(tester, mode: NotificationsDriverMode.inMemorySimulator);
    controller.memory.permission = NotificationPermission.granted;

    // The reminder preset: no channel, a 10 s delay, Snooze / Dismiss (not a composer action set).
    await _tap(tester, find.byKey(const Key('preset-reminder')));
    expect(find.text('Deliver in 10s'), findsOneWidget);
    expect(find.byKey(const Key('pending-reminder-standup')), findsOneWidget);
    expect(find.byKey(const Key('sim-reply-reminder-standup')), findsNothing);

    await _tap(tester, find.byKey(const Key('sim-fire-reminder-standup')));
    expect(find.byKey(const Key('pending-reminder-standup')), findsNothing);
    expect(find.byKey(const Key('delivered-reminder-standup')), findsOneWidget);
    expect(find.byKey(const Key('sim-reply-reminder-standup')), findsNothing, reason: 'no inline-reply action');

    // The silent preset has no actions: a tap carries no action id.
    await _tap(tester, find.byKey(const Key('preset-silent')));
    expect(find.text('No actions'), findsOneWidget);
    expect(find.text('Deliver now'), findsOneWidget);
    await _tap(tester, find.byKey(const Key('sim-click-sync-done')));
    expect(_textContaining('Clicked sync-done'), findsOneWidget);
    expect(_textContaining('Clicked sync-done · action'), findsNothing);
  });
}
