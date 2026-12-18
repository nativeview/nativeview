import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _MockHapticsTransport implements NvServiceTransport {
  final List<String> log = <String>[];
  bool failUnsupported = false;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != HapticsDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    if (failUnsupported) {
      throw DirectException(ModStatus.unsupported.code, 'no actuator');
    }
    final r = WireReader(request);
    switch (methodId) {
      case HapticsDirectConstants.methodImpact:
        final style = ImpactStyle.fromRaw(r.readU8());
        r.requireEnd();
        log.add('impact:${style.name}');
      case HapticsDirectConstants.methodNotification:
        final kind = NotificationHaptic.fromRaw(r.readU8());
        r.requireEnd();
        log.add('notification:${kind.name}');
      case HapticsDirectConstants.methodSelection:
        r.requireEnd();
        log.add('selection');
      case HapticsDirectConstants.methodInteraction:
        final kind = InteractionHaptic.fromRaw(r.readU8());
        r.requireEnd();
        log.add('interaction:${kind.name}');
      case HapticsDirectConstants.methodPrepare:
        final style = HapticStyle.fromRaw(r.readU8());
        r.requireEnd();
        log.add('prepare:${style.name}');
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
    return Uint8List(0);
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
    return invokeSync(serviceId, methodId, request);
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  test('DartHapticsHost and default registry HapticsClient call in-process with zero FFI hop', () {
    final recorder = RecordingHapticsAdapter();
    recorder.registerDefault();
    try {
      final client = HapticsClient();
      client.prepare(HapticStyle.impactHeavy);
      client.impact(ImpactStyle.heavy);
      client.notification(NotificationHaptic.success);
      client.selection();
      client.interaction(InteractionHaptic.toggleOn);
      expect(
        recorder.log,
        const <String>[
          'prepare:impactHeavy',
          'impact:heavy',
          'notification:success',
          'selection',
          'interaction:toggleOn',
        ],
      );
    } finally {
      NvServiceRegistry.unregisterProvider(HapticsDirectConstants.serviceId);
    }

    final unsupportedClient = DartHapticsHost().toClient();
    expect(
      () => unsupportedClient.selection(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('HapticsClient.transport over mock transport round-trips all methods and errors', () {
    final tx = _MockHapticsTransport();
    final client = HapticsClient.transport(tx);

    client.prepare(HapticStyle.selection);
    client.impact(ImpactStyle.rigid);
    client.notification(NotificationHaptic.warning);
    client.selection();
    client.interaction(InteractionHaptic.longPress);

    expect(
      tx.log,
      const <String>[
        'prepare:selection',
        'impact:rigid',
        'notification:warning',
        'selection',
        'interaction:longPress',
      ],
    );

    tx.failUnsupported = true;
    expect(
      () => client.impact(ImpactStyle.light),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  test('HapticsClient.transport over live libnv_runtime NvRuntimeRouterTransport round-trips methods and errors', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final recorder = RecordingHapticsAdapter();
    final host = DartHapticsHost(adapter: recorder);
    var failUnsupported = false;

    final invokeCallable = ffi.NativeCallable<NvHostInvokeNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> hostCtx,
        int serviceId,
        int methodId,
        int requestId,
        NvBufferSlice request,
        ffi.Pointer<ffi.Uint8> outBuf,
        int outCap,
        ffi.Pointer<ffi.Size> outLen,
      ) {
        if (outLen.address != 0) outLen.value = 0;
        if (serviceId != HapticsDirectConstants.serviceId) return HostStatus.unsupported.code;
        if (failUnsupported) return ModStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          final surface = nvSurfaceToken();
          final r = WireReader(reqBytes);
          switch (methodId) {
            case HapticsDirectConstants.methodImpact:
              host.impact(surface, ImpactStyle.fromRaw(r.readU8()));
              r.requireEnd();
            case HapticsDirectConstants.methodNotification:
              host.notification(surface, NotificationHaptic.fromRaw(r.readU8()));
              r.requireEnd();
            case HapticsDirectConstants.methodSelection:
              r.requireEnd();
              host.selection(surface);
            case HapticsDirectConstants.methodInteraction:
              host.interaction(surface, InteractionHaptic.fromRaw(r.readU8()));
              r.requireEnd();
            case HapticsDirectConstants.methodPrepare:
              host.prepare(surface, HapticStyle.fromRaw(r.readU8()));
              r.requireEnd();
            default:
              return HostStatus.unsupported.code;
          }
          return HostStatus.ok.code;
        } on DirectException catch (e) {
          return e.statusCode;
        }
      },
      exceptionalReturn: -8,
    );

    final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
    final transport = session.routerTransport();
    try {
      hcb.ref
        ..hostCtx = ffi.nullptr
        ..invoke = invokeCallable.nativeFunction
        ..channelPublish = ffi.nullptr;
      session.setHostCallbacks(hcb);

      final client = HapticsClient.transport(transport);
      client.prepare(HapticStyle.impactMedium);
      client.impact(ImpactStyle.medium);
      client.notification(NotificationHaptic.error);
      client.selection();
      client.interaction(InteractionHaptic.toggleOff);

      expect(
        recorder.log,
        const <String>[
          'prepare:impactMedium',
          'impact:medium',
          'notification:error',
          'selection',
          'interaction:toggleOff',
        ],
      );

      failUnsupported = true;
      expect(
        () => client.impact(ImpactStyle.soft),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
