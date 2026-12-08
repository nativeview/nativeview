import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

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
    const req = NotificationRequest(
      id: 'n-1',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    );

    expect(
      () => host.checkPermission(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      host.requestPermission(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.scheduleOrShow(surface, req),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.cancelNotification(surface, 'n-1'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.cancelAll(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => host.pollEvents(surface),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('wire and binary codecs round-trip requests, events, and push payloads', () {
    const req = NotificationRequest(
      id: 'deploy-42',
      title: 'Deploy Complete 🚀',
      body: 'Line 1\nLine 2',
      subtitle: 'Production',
      tag: 'deploys',
      urgency: NotificationUrgency.critical,
      silent: true,
      actionLabels: <String>['Open', 'Rollback'],
    );

    final wireW = WireWriter();
    req.encodeWire(wireW);
    final wireR = WireReader(wireW.toBytes());
    final reqFromWire = NotificationRequest.decodeWire(wireR);
    wireR.requireEnd();
    expect(reqFromWire.id, req.id);
    expect(reqFromWire.title, req.title);
    expect(reqFromWire.body, req.body);
    expect(reqFromWire.subtitle, req.subtitle);
    expect(reqFromWire.tag, req.tag);
    expect(reqFromWire.urgency, req.urgency);
    expect(reqFromWire.silent, req.silent);
    expect(reqFromWire.actionLabels, req.actionLabels);

    final binW = BinWriter();
    req.encodeBin(binW);
    final reqFromBin = NotificationRequest.decodeBin(BinReader(binW.toBytes()));
    expect(reqFromBin.id, req.id);
    expect(reqFromBin.title, req.title);
    expect(reqFromBin.subtitle, req.subtitle);
    expect(reqFromBin.tag, req.tag);
    expect(reqFromBin.urgency, req.urgency);
    expect(reqFromBin.silent, req.silent);
    expect(reqFromBin.actionLabels, req.actionLabels);

    const rec = NotificationEventRecord(
      kind: NotificationEventKind.clicked,
      id: 'deploy-42',
      actionIndex: 1,
    );
    final recWireW = WireWriter();
    rec.encodeWire(recWireW);
    final recWireR = WireReader(recWireW.toBytes());
    final recFromWire = NotificationEventRecord.decodeWire(recWireR);
    recWireR.requireEnd();
    expect(recFromWire.kind, NotificationEventKind.clicked);
    expect(recFromWire.id, 'deploy-42');
    expect(recFromWire.actionIndex, 1);

    final recBinW = BinWriter();
    rec.encodeBin(recBinW);
    final recFromBin = NotificationEventRecord.decodeBin(BinReader(recBinW.toBytes()));
    expect(recFromBin.kind, NotificationEventKind.clicked);
    expect(recFromBin.id, 'deploy-42');
    expect(recFromBin.actionIndex, 1);

    const clickedEv = NotificationsClickedEvent(id: 'deploy-42', actionIndex: 0);
    final decodedClick = NotificationsClickedEvent.decodeWire(clickedEv.encodeWire());
    expect(decodedClick.id, 'deploy-42');
    expect(decodedClick.actionIndex, 0);

    const dismissedEv = NotificationsDismissedEvent(id: 'deploy-42');
    final decodedDismiss = NotificationsDismissedEvent.decodeWire(dismissedEv.encodeWire());
    expect(decodedDismiss.id, 'deploy-42');

    expect(() => NotificationPermission.fromRaw(99), throwsArgumentError);
    expect(() => NotificationUrgency.fromRaw(99), throwsArgumentError);
    expect(() => NotificationEventKind.fromRaw(0), throwsArgumentError);
  });

  test('validation enforces policy caps, id constraints, and visible titles/actions', () {
    final host = MemoryNotificationsHost(initialPermission: NotificationPermission.granted);
    final client = NotificationsClient(host);

    void expectInvalid(NotificationRequest req) {
      expect(
        () => client.scheduleOrShow(req),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    }

    expectInvalid(const NotificationRequest(
      id: '',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    ));

    expectInvalid(NotificationRequest(
      id: 'a' * (NvNotificationsPolicy.maxNotificationIdBytes + 1),
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: const <String>[],
    ));

    expectInvalid(const NotificationRequest(
      id: 'has space',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    ));

    expectInvalid(const NotificationRequest(
      id: 'ok-id',
      title: '   \u200B  ',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    ));

    expectInvalid(NotificationRequest(
      id: 'too-many-actions',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: List<String>.generate(
        NvNotificationsPolicy.maxNotificationActionLabels + 1,
        (i) => 'Action $i',
      ),
    ));

    expectInvalid(const NotificationRequest(
      id: 'nul-body',
      title: 'Title',
      body: 'Bad\u0000Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>[],
    ));

    // All 5 newly single-sourced policy byte caps (title, body, subtitle, tag, actionLabel).
    expectInvalid(NotificationRequest(
      id: 'ok-id',
      title: 't' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1),
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: const <String>[],
    ));
    expectInvalid(NotificationRequest(
      id: 'ok-id',
      title: 'Title',
      body: 'b' * (NvNotificationsPolicy.maxNotificationBodyBytes + 1),
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: const <String>[],
    ));
    expectInvalid(NotificationRequest(
      id: 'ok-id',
      title: 'Title',
      body: 'Body',
      subtitle: 's' * (NvNotificationsPolicy.maxNotificationSubtitleBytes + 1),
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: const <String>[],
    ));
    expectInvalid(NotificationRequest(
      id: 'ok-id',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: 'g' * (NvNotificationsPolicy.maxNotificationTagBytes + 1),
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: const <String>[],
    ));
    expectInvalid(NotificationRequest(
      id: 'ok-id',
      title: 'Title',
      body: 'Body',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>['l' * (NvNotificationsPolicy.maxNotificationActionLabelBytes + 1)],
    ));

    // Control/Bidi sanitization & blank subtitle normalization.
    client.scheduleOrShow(const NotificationRequest(
      id: 'clean-1',
      title: 'Hi\u0007\u202EWorld',
      body: 'Line1\n\tLine2\u0001',
      subtitle: '   \u200B  ',
      tag: 'grp-1',
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>['Go\u0008Now'],
    ));
    final stored = host.activeNotifications.single;
    expect(stored.title, 'HiWorld');
    expect(stored.body, 'Line1\n\tLine2');
    expect(stored.subtitle, isNull);
    expect(stored.actionLabels, <String>['GoNow']);

    // simulateClick enforces actionIndex bounds [0, maxNotificationActionLabels) (P2-2).
    expect(
      () => host.simulateClick('clean-1', actionIndex: -1),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => host.simulateClick('clean-1', actionIndex: NvNotificationsPolicy.maxNotificationActionLabels),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    expect(
      () => client.cancelNotification(''),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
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
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    expect(host.pendingRequestCount, 0);
  });

  test('MemoryNotificationsHost + NotificationsClient lifecycle, FIFO overflow, and async cancel', () async {
    final host = MemoryNotificationsHost();
    final client = NotificationsClient(host);

    expect(client.checkPermission(), NotificationPermission.notDetermined);

    // Denied permission blocks scheduleOrShow with PermissionDenied.
    host.permission = NotificationPermission.denied;
    expect(
      () => client.scheduleOrShow(const NotificationRequest(
        id: 'blocked',
        title: 'Blocked',
        body: 'No perm',
        subtitle: null,
        tag: null,
        urgency: NotificationUrgency.normal,
        silent: false,
        actionLabels: <String>[],
      )),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );

    // Request permission transitions to Granted.
    host.requestPermissionResult = NotificationPermission.granted;
    expect(await client.requestPermission(requestId: 1), NotificationPermission.granted);
    expect(client.checkPermission(), NotificationPermission.granted);
    expect(host.pendingRequestCount, 0);

    // Schedule, replace same id, cancel one, cancel all.
    const req1 = NotificationRequest(
      id: 'n-1',
      title: 'First',
      body: 'Body 1',
      subtitle: 'Sub',
      tag: 'grp',
      urgency: NotificationUrgency.normal,
      silent: false,
      actionLabels: <String>['Reply'],
    );
    const req1Updated = NotificationRequest(
      id: 'n-1',
      title: 'Updated',
      body: 'Body 1b',
      subtitle: null,
      tag: 'grp',
      urgency: NotificationUrgency.critical,
      silent: true,
      actionLabels: <String>['Reply', 'Mute'],
    );
    const req2 = NotificationRequest(
      id: 'n-2',
      title: 'Second',
      body: 'Body 2',
      subtitle: null,
      tag: null,
      urgency: NotificationUrgency.low,
      silent: false,
      actionLabels: <String>[],
    );

    client.scheduleOrShow(req1);
    client.scheduleOrShow(req1Updated);
    client.scheduleOrShow(req2);
    expect(host.activeNotifications.length, 2);
    expect(host.activeNotifications.first.title, 'Updated');
    expect(host.deliveredHistory.length, 3);

    client.cancelNotification('n-1');
    expect(host.activeNotifications.map((n) => n.id).toList(), <String>['n-2']);
    expect(host.cancelledIds, <String>['n-1']);

    client.cancelAll();
    expect(host.activeNotifications, isEmpty);
    expect(host.cancelAllCount, 1);

    // Click/dismiss events drain atomically in FIFO order.
    host.simulateClick('ev-1');
    host.simulateClick('ev-2', actionIndex: 1);
    host.simulateDismiss('ev-3');
    final polled = client.pollEvents();
    expect(polled.length, 3);
    expect(polled[0].kind, NotificationEventKind.clicked);
    expect(polled[0].id, 'ev-1');
    expect(polled[0].actionIndex, isNull);
    expect(polled[1].kind, NotificationEventKind.clicked);
    expect(polled[1].id, 'ev-2');
    expect(polled[1].actionIndex, 1);
    expect(polled[2].kind, NotificationEventKind.dismissed);
    expect(polled[2].id, 'ev-3');
    expect(polled[2].actionIndex, isNull);
    expect(client.pollEvents(), isEmpty);

    // FIFO overflow eviction at NvNotificationsPolicy.maxNotificationPendingEvents.
    const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
    const overflow = 7;
    for (var i = 0; i < cap + overflow; i++) {
      host.simulateDismiss('overflow-$i');
    }
    final drained = client.pollEvents();
    expect(drained.length, cap);
    expect(drained.first.id, 'overflow-$overflow');
    expect(drained.last.id, 'overflow-${cap + overflow - 1}');
    expect(client.pollEvents(), isEmpty);

    // Pre-arrival cancel tombstone rejects immediately.
    client.cancel(99);
    await expectLater(
      client.requestPermission(requestId: 99),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );

    // Mid-flight cancel rejects pending future and ignores late completion.
    final gate = Completer<NotificationPermission>();
    host.asyncRequestPermissionHook = (_) => gate.future;
    final inFlight = client.requestPermission(requestId: 55);
    expect(host.pendingRequestCount, 1);
    client.cancel(55);
    expect(host.pendingRequestCount, 0);
    await expectLater(
      inFlight,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    gate.complete(NotificationPermission.provisional);
    await Future<void>.delayed(const Duration(milliseconds: 5));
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
      const req = NotificationRequest(
        id: 'ffi-notif-1',
        title: 'FFI Alert 🚀',
        body: 'Posted across dart:ffi',
        subtitle: 'Sub',
        tag: 'ffi',
        urgency: NotificationUrgency.critical,
        silent: false,
        actionLabels: <String>['Inspect'],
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
