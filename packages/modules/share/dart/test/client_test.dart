import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_share_dart/nativeview_share_dart.dart';
import 'package:test/test.dart';

final class _MockShareTransport implements NvServiceTransport {
  final List<SharePayload> shared = <SharePayload>[];

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != ShareDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    switch (methodId) {
      case ShareDirectConstants.methodCanShare:
        return (WireWriter()..putBool(true)).toBytes();
      case ShareDirectConstants.methodShare:
        final r = WireReader(request);
        final payload = SharePayload.decodeWire(r);
        r.requireEnd();
        validateSharePayload(payload);
        shared.add(payload);
        final w = WireWriter();
        const ShareResult(outcome: ShareOutcome.completed, activityType: 'mock.dart.share').encodeWire(w);
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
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
  test('InMemoryShareAdapter and default registry ShareClient work in-process with cancellation', () async {
    final adapter = InMemoryShareAdapter();
    adapter.registerDefault();
    try {
      final client = ShareClient();
      expect(client.canShare(), isTrue);

      final res = await client.share(
        const SharePayload(
          title: 'NativeView',
          text: 'Hello from Dart',
          url: 'https://nativeview.dev',
          filePaths: <String>[],
        ),
      );
      expect(res.outcome, ShareOutcome.completed);
      expect(res.activityType, 'memory.share');
      expect(adapter.sharedPayloads.length, 1);

      await expectLater(
        client.share(const SharePayload(filePaths: <String>[])),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      final gate = Completer<ShareResult>();
      final hanging = InMemoryShareAdapter(asyncShareHook: (_) => gate.future).toClient();
      final token = NvCancelToken();
      final fut = hanging.share(
        const SharePayload(text: 'cancel me', filePaths: <String>[]),
        cancelToken: token,
      );
      token.cancel();
      await expectLater(
        fut,
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );
    } finally {
      NvServiceRegistry.unregisterProvider(ShareDirectConstants.serviceId);
    }
  });

  test('ShareClient.transport over mock transport round-trips payloads and errors', () async {
    final tx = _MockShareTransport();
    final client = ShareClient.transport(tx);

    expect(client.canShare(), isTrue);
    final res = await client.share(
      const SharePayload(
        title: 'Wire Share',
        url: 'https://nativeview.dev/share',
        filePaths: <String>['/tmp/a.txt'],
      ),
    );
    expect(res.outcome, ShareOutcome.completed);
    expect(res.activityType, 'mock.dart.share');
    expect(tx.shared.single.filePaths, const <String>['/tmp/a.txt']);

    final preCancelled = NvCancelToken()..cancel();
    await expectLater(
      client.share(
        const SharePayload(text: 'skip', filePaths: <String>[]),
        cancelToken: preCancelled,
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
  });

  test('ShareClient.transport over live libnv_runtime NvRuntimeRouterTransport round-trips payloads', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final shared = <SharePayload>[];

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
        if (serviceId != ShareDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          switch (methodId) {
            case ShareDirectConstants.methodCanShare:
              reply = (WireWriter()..putBool(true)).toBytes();
            case ShareDirectConstants.methodShare:
              final r = WireReader(reqBytes);
              final payload = SharePayload.decodeWire(r);
              r.requireEnd();
              validateSharePayload(payload);
              shared.add(payload);
              final w = WireWriter();
              const ShareResult(outcome: ShareOutcome.completed, activityType: 'live.dart.share').encodeWire(w);
              reply = w.toBytes();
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

      final client = ShareClient.transport(transport);
      expect(client.canShare(), isTrue);
      final res = await client.share(
        const SharePayload(
          title: 'Live Dart',
          text: 'Hello live router',
          url: 'https://nativeview.dev',
          filePaths: <String>[],
        ),
      );
      expect(res.outcome, ShareOutcome.completed);
      expect(res.activityType, 'live.dart.share');
      expect(shared.length, 1);
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
