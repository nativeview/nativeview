import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_dart/nativeview_web_auth_dart.dart';
import 'package:test/test.dart';

final class _MockWebAuthTransport implements NvServiceTransport {
  _MockWebAuthTransport(this._adapter);
  final InMemoryWebAuthAdapter _adapter;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != WebAuthDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'wrong service');
    }
    if (methodId == WebAuthDirectConstants.methodCanAuthenticate) {
      final w = WireWriter()..putBool(_adapter.canAuthenticateSync());
      return w.toBytes();
    }
    if (methodId == WebAuthDirectConstants.methodCancelSession) {
      _adapter.cancelSessionSync();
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
    if (serviceId != WebAuthDirectConstants.serviceId ||
        methodId != WebAuthDirectConstants.methodAuthenticate) {
      throw DirectException(ModStatus.unsupported.code, 'unknown async');
    }
    final r = WireReader(request);
    final req = WebAuthRequest.decodeWire(r);
    r.requireEnd();
    final res = await _adapter.toClient().authenticate(req, cancelToken: cancelToken);
    final w = WireWriter();
    res.encodeWire(w);
    return w.toBytes();
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('InMemoryWebAuthAdapter and default registry WebAuthClient work in-process with cancel', () async {
    final mem = InMemoryWebAuthAdapter(deferred: true);
    mem.registerDefault();

    final client = WebAuthClient();
    expect(client.canAuthenticate(), isTrue);

    final req = const WebAuthRequest(
      url: 'https://idp.example.com/authorize?state=1',
      callbackScheme: 'nvauth',
      ephemeralSession: true,
    );
    final first = client.authenticate(req);
    mem.completePending('nvauth://callback?code=dart-ok&state=1');
    final res = await first;
    expect(res.outcome, WebAuthOutcome.completed);
    expect(res.callbackUrl, 'nvauth://callback?code=dart-ok&state=1');

    final token = NvCancelToken();
    final second = client.authenticate(req, cancelToken: token);
    token.cancel();
    await expectLater(
      second,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );

    final third = client.authenticate(req);
    client.cancelSession();
    final cancelled = await third;
    expect(cancelled.outcome, WebAuthOutcome.cancelled);
    expect(cancelled.callbackUrl, isNull);
  });

  test('WebAuthClient.transport over mock transport round-trips', () async {
    final mem = InMemoryWebAuthAdapter();
    final client = WebAuthClient.transport(_MockWebAuthTransport(mem));
    expect(client.canAuthenticate(), isTrue);

    final res = await client.authenticate(const WebAuthRequest(
      url: 'https://idp.example.com/authorize',
      callbackScheme: 'nvauth',
      ephemeralSession: true,
    ));
    expect(res.outcome, WebAuthOutcome.completed);
    expect(res.callbackUrl, startsWith('nvauth://callback?'));
  });

  test('WebAuthClient.transport over live libnv_runtime router round-trips', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final mem = InMemoryWebAuthAdapter();
    final host = DartWebAuthHost(adapter: mem);
    final reg = WebAuthHostRegistration(host);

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
        if (serviceId != WebAuthDirectConstants.serviceId) return ModStatus.unsupported.code;
        final surf = nvSurfaceToken();
        if (methodId == WebAuthDirectConstants.methodCanAuthenticate) {
          final w = WireWriter()..putBool(host.canAuthenticate(surf));
          final bytes = w.toBytes();
          outLen.value = bytes.length;
          if (bytes.length > outCap) return -1;
          outBuf.asTypedList(bytes.length).setAll(0, bytes);
          return ModStatus.ok.code;
        }
        if (methodId == WebAuthDirectConstants.methodCancelSession) {
          host.cancelSession(surf);
          outLen.value = 0;
          return ModStatus.ok.code;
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
      final client = WebAuthClient.transport(router);
      expect(client.canAuthenticate(), isTrue);
      client.cancelSession();
      expect(mem.cancelSessionCount, 1);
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
