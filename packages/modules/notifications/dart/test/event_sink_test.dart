import 'dart:async';

import 'package:nativeview_host/ffi.dart' show nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:nativeview_notifications_dart/testing.dart';
import 'package:test/test.dart';

/// Adapter whose live streams the test drives directly (errors included).
final class _StreamAdapter implements NotificationsPlatformAdapter {
  final clickedCtl = StreamController<NotificationsClickedEvent>.broadcast();
  final dismissedCtl = StreamController<NotificationsDismissedEvent>.broadcast();
  final tokensCtl = StreamController<NotificationsPushTokenChangedEvent>.broadcast();
  final pushesCtl = StreamController<NotificationsPushReceivedEvent>.broadcast();

  bool get hasListeners =>
      clickedCtl.hasListener || dismissedCtl.hasListener || tokensCtl.hasListener || pushesCtl.hasListener;

  @override
  Stream<NotificationsClickedEvent> get clicked => clickedCtl.stream;

  /// Runs synchronously when the host subscribes to [dismissed] (re-entrancy probes).
  void Function()? onDismissedSubscribe;

  /// Makes subscribing to [pushTokenChanged] throw.
  bool tokensThrow = false;

  @override
  Stream<NotificationsDismissedEvent> get dismissed => Stream<NotificationsDismissedEvent>.multi((listener) {
        onDismissedSubscribe?.call();
        final sub = dismissedCtl.stream.listen(listener.add, onError: listener.addError);
        listener.onCancel = sub.cancel;
      }, isBroadcast: true);

  @override
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged {
    if (tokensThrow) throw StateError('token stream unavailable');
    return tokensCtl.stream;
  }

  @override
  Stream<NotificationsPushReceivedEvent> get pushReceived => pushesCtl.stream;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// [_StreamAdapter] with a replaced [clicked] stream.
final class _DelegatingClicks implements NotificationsPlatformAdapter {
  _DelegatingClicks(this.inner, this.clicked);

  final _StreamAdapter inner;

  @override
  final Stream<NotificationsClickedEvent> clicked;

  @override
  Stream<NotificationsDismissedEvent> get dismissed => inner.dismissed;

  @override
  Stream<NotificationsPushTokenChangedEvent> get pushTokenChanged => inner.pushTokenChanged;

  @override
  Stream<NotificationsPushReceivedEvent> get pushReceived => inner.pushReceived;

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

const _reg = PushRegistration(
  transport: PushTransportKind.apns,
  token: 'a1b2c3',
  webPushP256dh: null,
  webPushAuth: null,
  sandbox: true,
);

PushMessageRecord _push(String id) => PushMessageRecord(
      id: id,
      title: 'Title',
      body: null,
      url: 'myapp://inbox',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'v')],
      receivedUnixMs: 1234,
      silent: false,
    );

void main() {
  late MemoryNotificationsHost host;
  late NotificationsEventCapture capture;

  setUp(() {
    host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    capture = NotificationsEventCapture();
  });

  tearDown(() {
    host.dispose();
    capture.close();
  });

  test('live clicks, replies, dismissals, pushes, and tokens reach the attached sink', () async {
    host.attachEventSink(capture.sink);
    expect(host.hasEventSink, isTrue);
    final surface = nvSurfaceToken();
    host.scheduleOrShow(
      surface,
      notificationRequest(
        'deploy-1',
        'Deploy',
        url: 'myapp://deploys/1',
        data: const <NotificationDataEntry>[NotificationDataEntry(key: 'env', value: 'prod')],
        actions: <NotificationAction>[
          notificationButton('open', 'Open', foreground: true),
          notificationButton('archive', 'Archive', foreground: false),
          notificationTextInput('reply', 'Reply', placeholder: 'Message'),
        ],
      ),
    );
    host.scheduleOrShow(surface, notificationRequest('body-1', 'Body'));
    host.scheduleOrShow(surface, notificationRequest('chat-1', 'Chat', actions: <NotificationAction>[
      notificationTextInput('reply', 'Reply', placeholder: 'Message'),
    ]));

    host.simulateClick('deploy-1', actionIndex: 1);
    host.simulateClick('body-1');
    host.simulateReply('chat-1', 0, 'On my way');
    host.simulateDismiss('gone-1');
    host.simulatePushReceived(_push('push-1'));
    await host.registerPush(surface, pushRegisterConfig());
    await pumpEventQueue();

    final clicked = capture.clicked;
    expect(clicked.map((e) => e.id), <String>['deploy-1', 'body-1', 'chat-1']);
    final action = clicked[0];
    expect(action.kind, NotificationEventKind.clicked);
    expect(action.actionId, 'archive');
    expect(action.actionIndex, 1);
    expect(action.foreground, isFalse, reason: 'background action button');
    expect(action.url, 'myapp://deploys/1');
    expect(action.data.single.key, 'env');
    expect(clicked[1].foreground, isTrue, reason: 'body click opens the app');
    expect(clicked[1].actionIndex, isNull);
    expect(clicked[2].kind, NotificationEventKind.replied);
    expect(clicked[2].replyText, 'On my way');
    expect(clicked[2].foreground, isFalse);
    expect(capture.dismissed, <String>['gone-1']);
    expect(capture.pushes.single.id, 'push-1');
    expect(capture.pushes.single.data.single.value, 'v');
    expect(capture.tokens.single.token, host.memory.nextPushRegistration.token);

    // Broadcast to every surface; only the token is retained for surfaces that attach later.
    expect(capture.events.every((e) => e.surfaceId == 0), isTrue);
    expect(
      capture.events.where((e) => e.retained).map((e) => e.event),
      everyElement(isA<NotificationsPushTokenChangedEvent>()),
    );
    expect(capture.events.where((e) => e.retained), hasLength(1));

    // The poll queues are independent and still hold every event.
    expect(host.pollEvents(surface).map((e) => e.id), <String>['deploy-1', 'body-1', 'chat-1', 'gone-1']);
    expect(host.pollPushMessages(surface).single.id, 'push-1');
  });

  test('tokens are emitted on registration and rotation only', () async {
    host.attachEventSink(capture.sink);
    final surface = nvSurfaceToken();
    await host.registerPush(surface, pushRegisterConfig());
    await host.registerPush(surface, pushRegisterConfig());
    host.simulatePushTokenRotation(host.memory.nextPushRegistration);
    host.simulatePushTokenRotation(_reg);
    host.simulatePushTokenRotation(_reg);
    await pumpEventQueue();
    expect(capture.tokens.map((r) => r.token), <String>['memory-push-token-1', 'a1b2c3']);
  });

  test('re-attaching swaps the sink without duplicate emissions', () async {
    final second = NotificationsEventCapture();
    try {
      host.attachEventSink(capture.sink);
      host.attachEventSink(capture.sink);
      host.simulateDismiss('once');
      await pumpEventQueue();
      expect(capture.dismissed, <String>['once']);

      host.attachEventSink(second.sink);
      host.simulateDismiss('second');
      await pumpEventQueue();
      expect(capture.dismissed, <String>['once'], reason: 'previous sink sees nothing after the swap');
      expect(second.dismissed, <String>['second']);
    } finally {
      host.detachEventSink();
      second.close();
    }
  });

  test('events queued before attach or after detach never reach the sink', () async {
    host.simulateDismiss('before');
    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(capture.events, isEmpty, reason: 'the poll queue, not the sink, owns earlier events');

    host.simulateDismiss('during');
    // Detaching before the stream delivers drops the in-flight event too.
    host.detachEventSink();
    expect(host.hasEventSink, isFalse);
    host.simulateDismiss('after');
    await pumpEventQueue();
    expect(capture.events, isEmpty);
    expect(host.pollEvents(nvSurfaceToken()).map((e) => e.id), <String>['before', 'during', 'after']);

    host.attachEventSink(capture.sink);
    host.simulateDismiss('again');
    await pumpEventQueue();
    expect(capture.dismissed, <String>['again']);
  });

  test('swapping the adapter moves forwarding to the new adapter and cancels the old one', () async {
    final first = _StreamAdapter();
    final second = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: first);
    try {
      adapterHost.attachEventSink(capture.sink);
      expect(first.hasListeners, isTrue);
      adapterHost.adapter = second;
      expect(first.hasListeners, isFalse, reason: 'no subscription leaks on the old adapter');
      expect(second.hasListeners, isTrue);
      first.dismissedCtl.add(const NotificationsDismissedEvent(id: 'old'));
      second.dismissedCtl.add(const NotificationsDismissedEvent(id: 'new'));
      await pumpEventQueue();
      expect(capture.dismissed, <String>['new']);

      adapterHost.detachEventSink();
      expect(second.hasListeners, isFalse);
      // Without a sink, an adapter swap does not subscribe.
      adapterHost.adapter = first;
      expect(first.hasListeners, isFalse);
    } finally {
      adapterHost.dispose();
    }
  });

  test('stream errors and sink rejections go to onError; forwarding continues', () async {
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: adapter);
    final errors = <Object>[];
    try {
      adapterHost.attachEventSink(capture.sink, onError: (e, _) => errors.add(e));
      adapter.clickedCtl.addError(DirectException(ModStatus.codec.code, 'bad clicked'));
      adapter.tokensCtl.add(const NotificationsPushTokenChangedEvent(registration: _reg));
      await pumpEventQueue();
      expect(capture.tokens.single.token, 'a1b2c3');

      capture.status = ModStatus.ioError.code;
      adapter.pushesCtl.add(NotificationsPushReceivedEvent(message: _push('rejected')));
      await pumpEventQueue();
      capture.status = ModStatus.ok.code;
      adapter.pushesCtl.add(NotificationsPushReceivedEvent(message: _push('accepted')));
      await pumpEventQueue();

      expect(errors, hasLength(2));
      expect((errors[0] as DirectException).statusCode, ModStatus.codec.code);
      expect((errors[1] as DirectException).statusCode, ModStatus.ioError.code);
      expect(capture.pushes.map((m) => m.id), <String>['rejected', 'accepted']);
    } finally {
      adapterHost.dispose();
    }
  });

  test('stream errors without onError are dropped, not raised', () async {
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: adapter);
    try {
      adapterHost.attachEventSink(capture.sink);
      adapter.dismissedCtl.addError(StateError('decode failure'));
      adapter.dismissedCtl.add(const NotificationsDismissedEvent(id: 'next'));
      await pumpEventQueue();
      expect(capture.dismissed, <String>['next']);
    } finally {
      adapterHost.dispose();
    }
  });

  test('dispose cancels forwarding for good', () async {
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: adapter)..attachEventSink(capture.sink);
    adapterHost.dispose();
    expect(adapter.hasListeners, isFalse);
    expect(adapterHost.hasEventSink, isFalse);
    expect(() => adapterHost.attachEventSink(capture.sink), throwsStateError);
    adapterHost.adapter = _StreamAdapter();
    adapter.dismissedCtl.add(const NotificationsDismissedEvent(id: 'late'));
    await pumpEventQueue();
    expect(capture.events, isEmpty);
    adapterHost.dispose();
  });

  test('a throwing emit (unencodable event) goes to onError; forwarding continues', () async {
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: adapter);
    final errors = <Object>[];
    try {
      adapterHost.attachEventSink(capture.sink, onError: (e, _) => errors.add(e));
      // A lone surrogate cannot be encoded as UTF-8.
      adapter.clickedCtl.add(NotificationsClickedEvent(
        event: notificationEvent(NotificationEventKind.clicked, 'ok', url: 'myapp://\uD800'),
      ));
      adapter.dismissedCtl.add(const NotificationsDismissedEvent(id: 'after'));
      await pumpEventQueue();
      expect(errors, hasLength(1));
      expect(errors.single, isNot(isA<DirectException>()), reason: 'the encoder threw, the sink never ran');
      expect(capture.clicked, isEmpty);
      expect(capture.dismissed, <String>['after']);
    } finally {
      adapterHost.dispose();
    }
  });

  test('a stream that throws on subscribe cancels the subscriptions already made', () {
    final adapter = _StreamAdapter()..tokensThrow = true;
    final adapterHost = DartNotificationsHost(adapter: adapter);
    expect(() => adapterHost.attachEventSink(capture.sink), throwsStateError);
    expect(adapter.hasListeners, isFalse, reason: 'clicked and dismissed were unsubscribed');
    expect(adapterHost.hasEventSink, isFalse);

    // A working adapter attaches again normally.
    adapter.tokensThrow = false;
    adapterHost.attachEventSink(capture.sink);
    expect(adapter.clickedCtl.hasListener && adapter.pushesCtl.hasListener, isTrue);
    adapterHost.dispose();
    expect(adapter.hasListeners, isFalse);
  });

  test('a synchronous re-entrant detach or dispose while subscribing leaks nothing', () async {
    for (final reenter in <void Function(DartNotificationsHost)>[
      (h) => h.detachEventSink(),
      (h) => h.dispose(),
    ]) {
      final adapter = _StreamAdapter();
      final adapterHost = DartNotificationsHost(adapter: adapter);
      adapter.onDismissedSubscribe = () => reenter(adapterHost);
      adapterHost.attachEventSink(capture.sink);
      await pumpEventQueue();
      expect(adapter.hasListeners, isFalse);
      expect(adapterHost.hasEventSink, isFalse);
      adapter.clickedCtl.add(NotificationsClickedEvent(event: notificationEvent(NotificationEventKind.clicked, 'x')));
      adapter.dismissedCtl.add(const NotificationsDismissedEvent(id: 'x'));
      await pumpEventQueue();
      expect(capture.events, isEmpty);
      adapterHost.dispose();
    }
  });

  test('a re-entrant re-attach while subscribing keeps exactly one subscription per stream', () async {
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: adapter);
    var reentered = false;
    adapter.onDismissedSubscribe = () {
      if (reentered) return;
      reentered = true;
      adapterHost.attachEventSink(capture.sink);
    };
    try {
      adapterHost.attachEventSink(capture.sink);
      adapter.dismissedCtl.add(const NotificationsDismissedEvent(id: 'once'));
      adapter.pushesCtl.add(NotificationsPushReceivedEvent(message: _push('once')));
      await pumpEventQueue();
      expect(capture.dismissed, <String>['once']);
      expect(capture.pushes.map((m) => m.id), <String>['once']);
    } finally {
      adapterHost.dispose();
    }
    expect(adapter.hasListeners, isFalse);
  });

  test('a failing adapter cancel does not surface as an uncaught error', () async {
    // A single-subscription stream hands its `onCancel` future to `cancel()`.
    final failing = StreamController<NotificationsClickedEvent>(
      onCancel: () => Future<void>.error(StateError('cancel failed')),
    );
    final adapter = _StreamAdapter();
    final adapterHost = DartNotificationsHost(adapter: _DelegatingClicks(adapter, failing.stream));
    adapterHost.attachEventSink(capture.sink);
    adapterHost.detachEventSink();
    await pumpEventQueue();
    adapterHost.dispose();
  });

  test('every new sink receives the retained registration once', () async {
    final surface = nvSurfaceToken();
    await host.registerPush(surface, pushRegisterConfig());
    host.attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(capture.tokens.map((r) => r.token), <String>['memory-push-token-1']);

    final next = NotificationsEventCapture();
    try {
      host.attachEventSink(next.sink);
      await pumpEventQueue();
      expect(next.tokens.map((r) => r.token), <String>['memory-push-token-1'], reason: 'replayed on attach');
      // Re-registering the same token is not a rotation; a new token is.
      await host.registerPush(surface, pushRegisterConfig());
      host.simulatePushTokenRotation(_reg);
      await pumpEventQueue();
      expect(next.tokens.map((r) => r.token), <String>['memory-push-token-1', 'a1b2c3']);
      expect(capture.tokens, hasLength(1), reason: 'the replaced sink sees nothing more');
    } finally {
      host.detachEventSink();
      next.close();
    }

    await host.unregisterPush(surface);
    final third = NotificationsEventCapture();
    try {
      host.attachEventSink(third.sink);
      await pumpEventQueue();
      expect(third.tokens, isEmpty, reason: 'nothing retained after unregistering');
    } finally {
      host.detachEventSink();
      third.close();
    }
  });

  test('the unsupported default adapter attaches and emits nothing', () async {
    final unbound = DartNotificationsHost()..attachEventSink(capture.sink);
    await pumpEventQueue();
    expect(capture.events, isEmpty);
    unbound.dispose();
  });
}
