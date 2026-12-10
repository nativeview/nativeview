import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

import 'support.dart';

typedef _CheckPermissionDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
);
typedef _RequestPermissionDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _ScheduleOrShowDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _CancelNotificationDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _CancelAllDart = int Function(ffi.Pointer<ffi.Void>, NvSurfaceToken);
typedef _PollEventsDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>,
  ffi.Pointer<ffi.Void>,
);
typedef _CancelDart = void Function(ffi.Pointer<ffi.Void>, NvSurfaceToken, int);

void main() {
  test('default DartNotificationsHost reports honest Unsupported when unbound', () async {
    final host = DartNotificationsHost();
    final surface = nvSurfaceToken();
    final req = notificationRequest('n-1', 'Title', body: 'Body');
    final unsupported = throwsStatus(ModStatus.unsupported);

    final caps = host.capabilities(surface);
    expect(caps.supportsActionButtons, isFalse);
    expect(caps.maxActions, 0);
    expect(caps.pushTransport, PushTransportKind.none);

    expect(() => host.checkPermission(surface), unsupported);
    await expectLater(host.requestPermission(surface), unsupported);
    expect(() => host.scheduleOrShow(surface, req), unsupported);
    expect(() => host.cancelNotification(surface, 'n-1'), unsupported);
    expect(() => host.cancelAll(surface), unsupported);
    expect(() => host.listPending(surface), unsupported);
    expect(() => host.listDelivered(surface), unsupported);
    expect(() => host.upsertChannel(surface, notificationChannel('c', 'C')), unsupported);
    expect(() => host.deleteChannel(surface, 'c'), unsupported);
    expect(() => host.setBadgeCount(surface, 1), unsupported);
    expect(() => host.setForegroundPresentation(surface, foregroundPresentationAll), unsupported);
    await expectLater(host.registerPush(surface, pushRegisterConfig()), unsupported);
    await expectLater(host.unregisterPush(surface), unsupported);
    expect(() => host.currentPushRegistration(surface), unsupported);
    expect(() => host.pollEvents(surface), unsupported);
    expect(() => host.pollPushMessages(surface), unsupported);
    expect(host.pendingRequestCount, 0);
  });

  test('wire and binary codecs round-trip v2 requests and events', () {
    final req = notificationRequest(
      'deploy-42',
      'Deploy Complete 🚀',
      body: 'Line 1\nLine 2',
      subtitle: 'Production',
      tag: 'deploys',
      channelId: 'ops',
      urgency: NotificationUrgency.critical,
      silent: true,
      badge: 3,
      url: 'app://deploys/42',
      trigger: const NotificationTrigger(
        kind: NotificationTriggerKind.delaySeconds,
        valueI64: 90,
        hour: 0,
        minute: 0,
        weekday: 0,
        repeats: true,
        exact: false,
      ),
      actions: <NotificationAction>[
        notificationButton('open', 'Open'),
        notificationTextInput('reply', 'Reply', placeholder: 'Message'),
      ],
      attachments: const <NotificationAttachment>[
        NotificationAttachment(
          uri: 'https://example.com/a.png',
          kind: NotificationAttachmentKind.image,
          mimeType: 'image/png',
        ),
      ],
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'build', value: '42')],
    );

    void expectSame(NotificationRequest got) {
      expect(got.id, req.id);
      expect(got.title, req.title);
      expect(got.body, req.body);
      expect(got.subtitle, req.subtitle);
      expect(got.tag, req.tag);
      expect(got.channelId, 'ops');
      expect(got.urgency, req.urgency);
      expect(got.silent, req.silent);
      expect(got.badge, 3);
      expect(got.url, 'app://deploys/42');
      expect(got.trigger?.kind, NotificationTriggerKind.delaySeconds);
      expect(got.trigger?.valueI64, 90);
      expect(got.trigger?.repeats, isTrue);
      expect(got.actions.map((a) => a.id), <String>['open', 'reply']);
      expect(got.actions[1].kind, NotificationActionKind.textInput);
      expect(got.actions[1].inputPlaceholder, 'Message');
      expect(got.actions[1].submitLabel, 'Send');
      expect(got.actions[0].foreground, isTrue);
      expect(got.attachments.single.mimeType, 'image/png');
      expect(got.data.single.value, '42');
    }

    final wireW = WireWriter();
    req.encodeWire(wireW);
    final wireR = WireReader(wireW.toBytes());
    expectSame(NotificationRequest.decodeWire(wireR));
    wireR.requireEnd();

    final binW = BinWriter();
    req.encodeBin(binW);
    expectSame(NotificationRequest.decodeBin(BinReader(binW.toBytes())));

    final rec = notificationEvent(
      NotificationEventKind.replied,
      'deploy-42',
      actionId: 'reply',
      actionIndex: 1,
      replyText: 'ship it',
      url: 'app://deploys/42',
      data: const <NotificationDataEntry>[NotificationDataEntry(key: 'k', value: 'v')],
      foreground: false,
    );
    final recWireW = WireWriter();
    rec.encodeWire(recWireW);
    final recWireR = WireReader(recWireW.toBytes());
    final recFromWire = NotificationEventRecord.decodeWire(recWireR);
    recWireR.requireEnd();
    expect(recFromWire.kind, NotificationEventKind.replied);
    expect(recFromWire.actionId, 'reply');
    expect(recFromWire.actionIndex, 1);
    expect(recFromWire.replyText, 'ship it');
    expect(recFromWire.data.single.key, 'k');
    expect(recFromWire.isRemote, isFalse);
    expect(recFromWire.foreground, isFalse);

    final recBinW = BinWriter();
    rec.encodeBin(recBinW);
    final recFromBin = NotificationEventRecord.decodeBin(BinReader(recBinW.toBytes()));
    expect(recFromBin.id, 'deploy-42');
    expect(recFromBin.replyText, 'ship it');
    expect(recFromBin.foreground, isFalse);

    final clickedEv = NotificationsClickedEvent(event: rec);
    final decodedClick = NotificationsClickedEvent.decodeWire(clickedEv.encodeWire());
    expect(decodedClick.event.id, 'deploy-42');
    expect(decodedClick.event.actionId, 'reply');

    const dismissedEv = NotificationsDismissedEvent(id: 'deploy-42');
    expect(NotificationsDismissedEvent.decodeWire(dismissedEv.encodeWire()).id, 'deploy-42');

    expect(() => NotificationPermission.fromRaw(99), throwsArgumentError);
    expect(() => NotificationUrgency.fromRaw(99), throwsArgumentError);
    expect(() => NotificationEventKind.fromRaw(0), throwsArgumentError);
    expect(NotificationEventKind.fromRaw(3), NotificationEventKind.replied);
  });

  test('DartNotificationsHost.requestPermission guards completer when adapter cancels synchronously before throwing', () async {
    late final DartNotificationsHost host;
    final adapter = InMemoryNotificationsAdapter(
      asyncRequestPermissionHook: (_) {
        host.cancel(77);
        throw StateError('sync failure after cancel');
      },
    );
    host = DartNotificationsHost(adapter: adapter);
    await expectLater(
      host.requestPermission(nvSurfaceToken(), requestId: 77),
      throwsStatus(ModStatus.cancelled),
    );
    expect(host.pendingRequestCount, 0);
  });

  test('NotificationsHostRegistration FFI thunks, async completion, cancel, and post-close suppression', () async {
    final host = MemoryNotificationsHost(
      initialPermission: NotificationPermission.notDetermined,
      requestPermissionResult: NotificationPermission.granted,
    );
    final reg = NotificationsHostRegistration(host);

    final doneCalls = <(int, int, Uint8List)>[];
    final doneCallable = ffi.NativeCallable<NvAsyncBytesDoneNative>.isolateLocal(
      (ffi.Pointer<ffi.Void> _, int reqId, int status, ffi.Pointer<ffi.Uint8> ptr, int len) {
        final bytes = directTryReadBorrowedBytes(ptr, len) ?? Uint8List(0);
        doneCalls.add((reqId, status, Uint8List.fromList(bytes)));
      },
    );

    try {
      final ops = reg.opsPointer.ref;
      expect(ops.header.abiVersion, nvDirectAbiVersion);
      expect(ops.header.interfaceId, NotificationsHostRegistration.serviceId);
      expect(Key64.fromInt(ops.header.schemaHash), NotificationsHostRegistration.schemaHash);

      final checkPermFn = ops.checkPermission.asFunction<_CheckPermissionDart>();
      final reqPermFn = ops.requestPermission.asFunction<_RequestPermissionDart>();
      final scheduleFn = ops.scheduleOrShow.asFunction<_ScheduleOrShowDart>();
      final cancelNotifFn = ops.cancelNotification.asFunction<_CancelNotificationDart>();
      final cancelAllFn = ops.cancelAll.asFunction<_CancelAllDart>();
      final pollFn = ops.pollEvents.asFunction<_PollEventsDart>();
      final cancelFn = ops.cancel.asFunction<_CancelDart>();
      final surface = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

      // 1. Sync checkPermission returns NotDetermined.
      HybridArena.using<void>((arena) {
        final outPerm = arena.allocBytes(1);
        expect(checkPermFn(ops.hostCtx, surface, outPerm), ModStatus.ok.code);
        expect(NotificationPermission.fromRaw(outPerm.value), NotificationPermission.notDetermined);
      });

      // 2. Async requestPermission completes via doneCallable with Granted (2).
      expect(reqPermFn(ops.hostCtx, surface, 101, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      await Future<void>.delayed(const Duration(milliseconds: 10));
      expect(doneCalls.length, 1);
      expect(doneCalls.single.$1, 101);
      expect(doneCalls.single.$2, ModStatus.ok.code);
      expect(NotificationPermission.fromRaw(doneCalls.single.$3.single), NotificationPermission.granted);

      // 3. Sync scheduleOrShow + cancelNotification + cancelAll + pollEvents via C-ABI pointers.
      final req = notificationRequest(
        'ffi-notif-1',
        'FFI Alert 🚀',
        body: 'Posted across dart:ffi',
        subtitle: 'Sub',
        tag: 'ffi',
        urgency: NotificationUrgency.critical,
        actions: <NotificationAction>[notificationButton('inspect', 'Inspect')],
      );
      HybridArena.using<void>((arena) {
        final w = WireWriter();
        req.encodeWire(w);
        final slice = arena.bufferSlice(w.toBytes());
        expect(scheduleFn(ops.hostCtx, surface, slice.ptr, slice.len), ModStatus.ok.code);
        expect(host.activeNotifications.length, 1);

        final idSlice = arena.strSlice('ffi-notif-1');
        expect(cancelNotifFn(ops.hostCtx, surface, idSlice.ptr, idSlice.len), ModStatus.ok.code);
        expect(host.activeNotifications, isEmpty);
        expect(cancelAllFn(ops.hostCtx, surface), ModStatus.ok.code);
      });

      host.simulateClick('ffi-notif-1', actionIndex: 0);
      final sink = DirectBytesSink();
      try {
        expect(pollFn(ops.hostCtx, surface, sink.nativeFunction, sink.context), ModStatus.ok.code);
        final r = WireReader(sink.bytes);
        final count = r.readU32();
        expect(count, 1);
        final ev = NotificationEventRecord.decodeWire(r);
        r.requireEnd();
        expect(ev.kind, NotificationEventKind.clicked);
        expect(ev.id, 'ffi-notif-1');
        expect(ev.actionIndex, 0);
        expect(ev.actionId, isNull, reason: 'notification was cancelled before the click');
      } finally {
        sink.close();
      }

      // 4. Async cancel via listener thunk cancels in-flight op and suppresses completion.
      final cancelGate = Completer<NotificationPermission>();
      host.asyncRequestPermissionHook = (_) => cancelGate.future;
      expect(reqPermFn(ops.hostCtx, surface, 102, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      expect(host.pendingRequestCount, 1);
      cancelFn(ops.hostCtx, surface, 102);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(host.pendingRequestCount, 0);
      cancelGate.complete(NotificationPermission.denied);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls.length, 1);

      // 5. Post-close completion is suppressed.
      final closeGate = Completer<NotificationPermission>();
      host.asyncRequestPermissionHook = (_) => closeGate.future;
      expect(reqPermFn(ops.hostCtx, surface, 103, doneCallable.nativeFunction, ffi.nullptr), ModStatus.ok.code);
      reg.close();
      expect(reg.isClosed, isTrue);
      expect(host.pendingRequestCount, 0);
      closeGate.complete(NotificationPermission.granted);
      await Future<void>.delayed(const Duration(milliseconds: 15));
      expect(doneCalls.length, 1);
      reg.close(); // idempotent
    } finally {
      reg.close();
      doneCallable.close();
    }
  });
}
