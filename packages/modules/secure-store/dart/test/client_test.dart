import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_secure_store_dart/nativeview_secure_store_dart.dart';
import 'package:test/test.dart';

final class _MockSecureStoreTransport implements NvServiceTransport {
  final _backing = InMemorySecureStoreBackend();

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    expect(serviceId, SecureStoreDirectConstants.serviceId);
    final r = WireReader(request);
    final svc = r.readStr();
    final acct = r.readStr();
    validateSecureStoreKey(svc, acct);
    switch (methodId) {
      case SecureStoreDirectConstants.methodGet:
        r.requireEnd();
        final v = _backing.get(svc, acct);
        if (v == null) return Uint8List.fromList(<int>[0]);
        return Uint8List.fromList(<int>[1, ...v]);
      case SecureStoreDirectConstants.methodSet:
        final sec = r.readBytes();
        r.requireEnd();
        _backing.set(svc, acct, sec);
        return Uint8List(0);
      case SecureStoreDirectConstants.methodDelete:
        r.requireEnd();
        return Uint8List.fromList(<int>[_backing.delete(svc, acct) ? 1 : 0]);
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown');
    }
  }

  @override
  Future<Uint8List> invokeAsync(int serviceId, int methodId, Uint8List request, {NvCancelToken? cancelToken}) =>
      Future<Uint8List>.error(DirectException(ModStatus.unsupported.code, 'sync-only'));

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void _exercise(SecureStoreClient client) {
  expect(client.getValue('com.example.app', 'token'), isNull);
  final bin = Uint8List.fromList(<int>[0x00, 0x01, 0x7F, 0xFF, 0x42]);
  client.setValue('com.example.app', 'token', bin);
  expect(client.getValue('com.example.app', 'token'), bin);

  client.setValue('com.example.app', 'empty', Uint8List(0));
  expect(client.getValue('com.example.app', 'empty'), isEmpty);

  expect(
    () => client.getValue('', 'token'),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
  );
  expect(client.delete('com.example.app', 'token'), isTrue);
  expect(client.delete('com.example.app', 'token'), isFalse);
  expect(client.getValue('com.example.app', 'token'), isNull);
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('InMemorySecureStoreBackend and default registry SecureStoreClient work in-process', () {
    InMemorySecureStoreBackend().registerDefault();
    _exercise(SecureStoreClient());
  });

  test('SecureStoreClient.transport over mock transport round-trips secrets', () {
    _exercise(SecureStoreClient.transport(_MockSecureStoreTransport()));
  });

  test('SecureStoreClient.transport over live libnv_runtime router round-trips secrets', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final backing = InMemorySecureStoreBackend();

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
        if (serviceId != SecureStoreDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          final r = WireReader(reqBytes);
          final svc = r.readStr();
          final acct = r.readStr();
          validateSecureStoreKey(svc, acct);
          late final Uint8List reply;
          switch (methodId) {
            case SecureStoreDirectConstants.methodGet:
              r.requireEnd();
              final v = backing.get(svc, acct);
              reply = v == null ? Uint8List.fromList(<int>[0]) : Uint8List.fromList(<int>[1, ...v]);
            case SecureStoreDirectConstants.methodSet:
              final sec = r.readBytes();
              r.requireEnd();
              backing.set(svc, acct, sec);
              reply = Uint8List(0);
            case SecureStoreDirectConstants.methodDelete:
              r.requireEnd();
              reply = Uint8List.fromList(<int>[backing.delete(svc, acct) ? 1 : 0]);
            default:
              return HostStatus.unsupported.code;
          }
          if (outLen.address != 0) outLen.value = reply.length;
          if (reply.length > outCap) return HostStatus.bufferTooSmall.code;
          if (reply.isNotEmpty && outBuf.address != 0) {
            outBuf.asTypedList(reply.length).setAll(0, reply);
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

      _exercise(SecureStoreClient.transport(transport));
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
