import 'dart:async';
import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_notifications_dart/nativeview_notifications_dart.dart';
import 'package:test/test.dart';

final class _MockNotificationsTransport implements NvServiceTransport {
  final List<StreamController<NvRawHostEvent>> _subs = <StreamController<NvRawHostEvent>>[];
  final Map<int, Uint8List> _retained = <int, Uint8List>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != NotificationsDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'wrong service');
    }
    if (methodId == NotificationsDirectConstants.methodCheckPermission) {
      return Uint8List.fromList(<int>[NotificationPermission.granted.rawValue]);
    }
    if (methodId == NotificationsDirectConstants.methodCancelAll) {
      return Uint8List(0);
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (methodId == NotificationsDirectConstants.methodRequestPermission) {
      return Uint8List.fromList(<int>[NotificationPermission.granted.rawValue]);
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown async');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    if (serviceId != NotificationsDirectConstants.serviceId) {
      return const Stream<NvRawHostEvent>.empty();
    }
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        _subs.add(ctrl);
        for (final entry in _retained.entries) {
          ctrl.add(NvRawHostEvent(
            serviceId: serviceId,
            eventId: entry.key,
            flags: 1,
            payload: entry.value,
          ));
        }
      },
      onCancel: () {
        _subs.remove(ctrl);
      },
    );
    return ctrl.stream;
  }

  void emit(int eventId, Uint8List payload, {bool retained = false}) {
    if (retained) _retained[eventId] = payload;
    final ev = NvRawHostEvent(
      serviceId: NotificationsDirectConstants.serviceId,
      eventId: eventId,
      flags: retained ? 1 : 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      await c.close();
    }
    _subs.clear();
  }
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('InMemoryNotificationsAdapter and default registry NotificationsClient work in-process', () async {
    final mem = InMemoryNotificationsAdapter();
    mem.registerDefault();

    final client = NotificationsClient();
    expect(client.capabilities().supportsChannels, isTrue);
    expect(client.checkPermission(), NotificationPermission.notDetermined);
    mem.requestPermissionResult = NotificationPermission.granted;
    expect(await client.requestPermission(), NotificationPermission.granted);

    client.scheduleOrShow(notificationRequest('dart-1', 'Hello', body: 'World'));
    expect(client.listDelivered(), <String>['dart-1']);
    client.cancelNotification('dart-1');
    expect(client.listDelivered(), isEmpty);
  });

  test('NotificationsClient.transport over mock covers all 6 events, fan-out, unsubscribe, retained, malformed, stress', () async {
    final tx = _MockNotificationsTransport();
    final client = NotificationsClient.transport(tx);
    expect(client.checkPermission(), NotificationPermission.granted);
    expect(await client.requestPermission(), NotificationPermission.granted);

    // Emit retained push_token_changed & live_push_to_start_token before subscribing.
    tx.emit(
      NotificationsDirectConstants.eventPushTokenChanged,
      const NotificationsPushTokenChangedEvent(
        registration: PushRegistration(
          transport: PushTransportKind.apns,
          token: 'dart-apns-retained',
          sandbox: false,
        ),
      ).encodeWire(),
      retained: true,
    );
    tx.emit(
      NotificationsDirectConstants.eventLivePushToStartToken,
      const NotificationsLivePushToStartTokenEvent(tokenHex: 'pts-dart-hex').encodeWire(),
      retained: true,
    );

    expect((await client.pushTokenChanged.first).registration.token, 'dart-apns-retained');
    expect((await client.livePushToStartToken.first).tokenHex, 'pts-dart-hex');

    // Fan-out + unsubscribe on dismissed.
    final d1 = <String>[];
    final d2 = <String>[];
    final sub1 = client.dismissed.listen((e) => d1.add(e.id));
    final sub2 = client.dismissed.listen((e) => d2.add(e.id));
    tx.emit(NotificationsDirectConstants.eventDismissed, Uint8List.fromList(utf8.encode('d-1')));
    await Future<void>.delayed(Duration.zero);
    await sub1.cancel();
    tx.emit(NotificationsDirectConstants.eventDismissed, Uint8List.fromList(utf8.encode('d-2')));
    await Future<void>.delayed(Duration.zero);
    await sub2.cancel();
    expect(d1, <String>['d-1']);
    expect(d2, <String>['d-1', 'd-2']);

    // Malformed payload resilience + clicked, pushReceived, livePushToken.
    final clickedF = client.clicked.first;
    final pushF = client.pushReceived.first;
    final liveF = client.livePushToken.first;

    tx.emit(NotificationsDirectConstants.eventClicked, Uint8List.fromList(<int>[0xFF, 0xFE, 0xFD]));
    tx.emit(
      NotificationsDirectConstants.eventClicked,
      const NotificationsClickedEvent(
        event: NotificationEventRecord(
          kind: NotificationEventKind.clicked,
          id: 'click-ok',
          data: <NotificationDataEntry>[],
          isRemote: false,
          foreground: true,
        ),
      ).encodeWire(),
    );
    tx.emit(
      NotificationsDirectConstants.eventPushReceived,
      const NotificationsPushReceivedEvent(
        message: PushMessageRecord(
          id: 'push-1',
          title: 'Hi',
          silent: false,
          data: <NotificationDataEntry>[],
          receivedUnixMs: 1,
        ),
      ).encodeWire(),
    );
    tx.emit(
      NotificationsDirectConstants.eventLivePushToken,
      const NotificationsLivePushTokenEvent(id: 'dl-1', tokenHex: 'cafe').encodeWire(),
    );

    expect((await clickedF).event.id, 'click-ok');
    expect((await pushF).message.id, 'push-1');
    final liveEv = await liveF;
    expect('${liveEv.id}:${liveEv.tokenHex}', 'dl-1:cafe');

    // Stress: 200 rapid dismissed events in FIFO order.
    final stressF = client.dismissed.take(200).map((e) => e.id).toList();
    for (var i = 0; i < 200; i++) {
      tx.emit(NotificationsDirectConstants.eventDismissed, Uint8List.fromList(utf8.encode('s-$i')));
    }
    final stress = await stressF;
    expect(stress.length, 200);
    expect(stress.first, 's-0');
    expect(stress.last, 's-199');
    await tx.closeAll();
  });

  test('NotificationsClient.transport over live libnv_runtime router round-trips calls and events', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final mem = InMemoryNotificationsAdapter(initialPermission: NotificationPermission.granted);
    final host = DartNotificationsHost(adapter: mem);
    final reg = NotificationsHostRegistration(host);

    final invokeCb = ffi.NativeCallable<NvHostInvokeNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> hostCtx,
        int serviceId,
        int methodId,
        int requestId,
        NvBufferSlice req,
        ffi.Pointer<ffi.Uint8> outBuf,
        int outCap,
        ffi.Pointer<ffi.Size> outLen,
      ) {
        if (outLen.address != 0) outLen.value = 0;
        if (serviceId != NotificationsDirectConstants.serviceId) return HostStatus.unsupported.code;
        if (methodId == NotificationsDirectConstants.methodCheckPermission) {
          final perm = host.checkPermission(nvSurfaceToken());
          outLen.value = 1;
          if (outCap < 1) return HostStatus.bufferTooSmall.code;
          outBuf[0] = perm.rawValue;
          return HostStatus.ok.code;
        }
        return HostStatus.unsupported.code;
      },
      exceptionalReturn: -8,
    );

    final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
    hcb.ref
      ..hostCtx = reg.opsPointer.cast<ffi.Void>()
      ..invoke = invokeCb.nativeFunction
      ..channelPublish = ffi.nullptr;

    final router = session.routerTransport();
    try {
      session.setHostCallbacks(hcb);
      final client = NotificationsClient.transport(router);
      expect(client.checkPermission(), NotificationPermission.granted);

      final gotF = client.dismissed.first.timeout(const Duration(seconds: 2));
      session.pushHostEvent(
        NotificationsDirectConstants.serviceId,
        NotificationsDirectConstants.eventDismissed,
        Uint8List.fromList(utf8.encode('rt-dart-1')),
      );
      expect((await gotF).id, 'rt-dart-1');
    } finally {
      router.dispose();
      session.setHostCallbacks(ffi.nullptr);
      NativeHeap.free(hcb);
      invokeCb.close();
      reg.close();
      session.dispose();
    }
  });
}
