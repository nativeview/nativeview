import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/testing.dart';
import 'package:nativeview_notifications_flutter/ffi.dart';

import 'support.dart';

/// Live Flutter plugin events (`EventChannel`) forwarded by `DartNotificationsHost` into the
/// runtime's Direct-FFI event sink.
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late FakeEventSource source;
  late NotificationsEventCapture capture;
  late DartNotificationsHost host;

  const registration = PushRegistration(
    transport: PushTransportKind.apns,
    token: 'a1b2c3',
    webPushP256dh: null,
    webPushAuth: null,
    sandbox: true,
  );

  setUp(() {
    FakeNativeHost().install();
    source = FakeEventSource()..install();
    capture = NotificationsEventCapture();
    host = createFlutterNotificationsHost(platformOverride: TargetPlatform.iOS);
  });

  tearDown(() {
    host.dispose();
    capture.close();
    uninstallFakes();
  });

  test('clicked, dismissed, pushReceived, and pushTokenChanged reach the sink once each', () async {
    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(source.listens, 1, reason: 'one native subscription for all four streams');

    final click = notificationEvent(
      NotificationEventKind.clicked,
      'deploy-1',
      actionId: 'archive',
      actionIndex: 1,
      url: 'myapp://deploys/1',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'env', value: 'prod')],
      foreground: false,
    );
    final bodyTap = notificationEvent(NotificationEventKind.clicked, 'deploy-2', isRemote: true);
    final reply = notificationEvent(
      NotificationEventKind.replied,
      'chat-1',
      actionId: 'reply',
      actionIndex: 0,
      replyText: 'On my way',
      foreground: false,
    );
    const push = PushMessageRecord(
      id: 'push-1',
      title: 'Hello',
      body: null,
      url: null,
      data: <NotificationDataEntry>[],
      receivedUnixMs: 42,
      silent: true,
    );
    source
      ..send(nvNotificationsEventClicked, wire(click.encodeWire))
      ..send(nvNotificationsEventClicked, wire(bodyTap.encodeWire))
      ..send(nvNotificationsEventClicked, wire(reply.encodeWire))
      ..send(nvNotificationsEventDismissed, 'gone-1')
      ..send(nvNotificationsEventPushReceived, wire(push.encodeWire))
      ..send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire))
      // The same registration again is not a rotation.
      ..send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire));
    await pumpEventQueue();

    final clicked = capture.clicked;
    expect(clicked.map((e) => e.id), <String>['deploy-1', 'deploy-2', 'chat-1']);
    expect(clicked[0].actionId, 'archive');
    expect(clicked[0].actionIndex, 1);
    expect(clicked[0].foreground, isFalse, reason: 'background action survives the forwarding');
    expect(clicked[0].url, 'myapp://deploys/1');
    expect(clicked[0].data.single.value, 'prod');
    expect(clicked[1].foreground, isTrue);
    expect(clicked[1].isRemote, isTrue);
    expect(clicked[2].kind, NotificationEventKind.replied);
    expect(clicked[2].replyText, 'On my way');
    expect(capture.dismissed, <String>['gone-1']);
    expect(capture.pushes.single.id, 'push-1');
    expect(capture.pushes.single.silent, isTrue);
    expect(capture.tokens.single.token, 'a1b2c3');
    expect(capture.events.every((e) => e.surfaceId == 0), isTrue);
    expect(capture.events.where((e) => e.retained).single.event, isA<NotificationsPushTokenChangedEvent>());
  });

  test('malformed channel events go to onError and never reach the sink', () async {
    final errors = <Object>[];
    host.attachEventSink(capture.sink, onError: (e, _) => errors.add(e));
    await pumpEventQueue();
    source
      ..send(nvNotificationsEventClicked, 'not bytes')
      ..send(
        nvNotificationsEventClicked,
        wire(notificationEvent(NotificationEventKind.clicked, 'x', foreground: false).encodeWire),
      )
      ..send(nvNotificationsEventDismissed, 'bad id')
      ..send(nvNotificationsEventDismissed, 'ok-1');
    source.sink!.error(code: 'NV_-7', message: 'io');
    await pumpEventQueue();
    expect(capture.dismissed, <String>['ok-1']);
    expect(capture.clicked, isEmpty);
    final codes = errors.whereType<DirectException>().map((e) => e.statusCode).toList();
    expect(codes.where((c) => c == ModStatus.codec.code), hasLength(3));
    // A channel failure concerns every stream; each forwarded stream reports it.
    expect(codes.where((c) => c == ModStatus.ioError.code), hasLength(4));
  });

  test('detach and dispose cancel the native subscription', () async {
    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(source.listens, 1);
    source.send(nvNotificationsEventDismissed, 'one');
    await pumpEventQueue();

    host.detachEventSink();
    await pumpEventQueue();
    expect(source.cancels, 1, reason: 'no listener is left on the EventChannel');
    expect(source.sink, isNull);

    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(source.listens, 2);
    source.send(nvNotificationsEventDismissed, 'two');
    await pumpEventQueue();
    expect(capture.dismissed, <String>['one', 'two'], reason: 'no duplicates across re-attach');

    host.dispose();
    await pumpEventQueue();
    expect(source.cancels, 2);
    expect(() => host.attachEventSink(capture.sink), throwsStateError);
  });

  test('a re-attached sink receives the retained registration', () async {
    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    source.send(nvNotificationsEventPushTokenChanged, wire(registration.encodeWire));
    await pumpEventQueue();
    host.detachEventSink();

    final next = NotificationsEventCapture();
    try {
      host.attachEventSink(next.sink);
      await pumpEventQueue();
      expect(next.tokens.single.token, 'a1b2c3', reason: 'a new runtime learns the current token');
      expect(capture.tokens, hasLength(1));
    } finally {
      host.detachEventSink();
      next.close();
    }
  });

  test('a plugin found missing after attach moves the sink to the fallback live events', () async {
    // The EventChannel answers, but the MethodChannel has no native handler.
    messenger.setMockMethodCallHandler(hostChannel, null);
    final memory = InMemoryNotificationsAdapter();
    final errors = <Object>[];
    final probed = createFlutterNotificationsHost(
      platformOverride: TargetPlatform.android,
      fallback: memory,
      onAsyncError: (e, _) => errors.add(e),
    );
    try {
      probed.attachEventSink(capture.sink);
      // The first live listener probes the plugin; MissingPluginException rebinds every stream.
      await pumpEventQueue();
      expect(source.cancels, source.listens, reason: 'the native subscription is released');
      memory
        ..simulateDismiss('fallback-1')
        ..simulatePushReceived(const PushMessageRecord(
          id: 'fallback-push',
          title: null,
          body: null,
          url: null,
          data: <NotificationDataEntry>[],
          receivedUnixMs: 1,
          silent: true,
        ));
      await pumpEventQueue();
      expect(capture.dismissed, <String>['fallback-1']);
      expect(capture.pushes.single.id, 'fallback-push');
      expect(errors, isEmpty, reason: 'a missing plugin is a fallback, not an error');

      // Re-attaching binds straight to the fallback.
      probed.attachEventSink(capture.sink);
      memory.simulateDismiss('fallback-2');
      await pumpEventQueue();
      expect(capture.dismissed, <String>['fallback-1', 'fallback-2']);
    } finally {
      probed.dispose();
    }
  });

  test('a MethodChannel call that finds the plugin missing rebinds an existing listener', () async {
    final memory = InMemoryNotificationsAdapter();
    final adapter = FlutterNotificationsAdapter(platformOverride: TargetPlatform.iOS, fallback: memory);
    final dismissed = <String>[];
    final sub = adapter.dismissed.listen((e) => dismissed.add(e.id));
    await pumpEventQueue();
    source.send(nvNotificationsEventDismissed, 'native-1');
    await pumpEventQueue();

    messenger.setMockMethodCallHandler(hostChannel, null);
    await adapter.checkPermissionAsync();
    memory.simulateDismiss('fallback-1');
    source.sink?.success(<Object?>[nvNotificationsEventDismissed, 'native-late']);
    await pumpEventQueue();
    expect(dismissed, <String>['native-1', 'fallback-1']);
    await sub.cancel();
  });

  test('off the native platforms the fallback adapter feeds the sink', () async {
    final memory = InMemoryNotificationsAdapter();
    final desktop = createFlutterNotificationsHost(platformOverride: TargetPlatform.linux, fallback: memory);
    try {
      desktop.attachEventSink(capture.sink);
      memory.simulateDismiss('linux-1');
      await pumpEventQueue();
      expect(capture.dismissed, <String>['linux-1']);
      expect(source.listens, 0);
    } finally {
      desktop.dispose();
    }
  });
}
