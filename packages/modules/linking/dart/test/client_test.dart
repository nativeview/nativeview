import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/nativeview_linking_dart.dart';
import 'package:test/test.dart';

final class _MockLinkingTransport implements NvServiceTransport {
  final List<String> opened = <String>[];
  final List<String> pending = <String>[];
  final List<StreamController<NvRawHostEvent>> _subs = <StreamController<NvRawHostEvent>>[];
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != LinkingDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    switch (methodId) {
      case LinkingDirectConstants.methodOpenUrl:
        final url = nvDecodeRawStr(request);
        validateLinkingUrl(url, denyDangerousSchemes: true);
        opened.add(url);
        return Uint8List(0);
      case LinkingDirectConstants.methodCanOpenUrl:
        final url = nvDecodeRawStr(request);
        final uri = validateCanOpenLinkingUrl(url);
        final ok = uri != null && (uri.scheme == 'https' || uri.scheme == 'nvdemo');
        return (WireWriter()..putBool(ok)).toBytes();
      case LinkingDirectConstants.methodTakePendingUrl:
        final next = pending.isEmpty ? null : pending.removeAt(0);
        return nvEncodeOptRawStr(next);
      case LinkingDirectConstants.methodIsAppClip:
        return (WireWriter()..putBool(false)).toBytes();
      case LinkingDirectConstants.methodPresentAppClipOverlay:
      case LinkingDirectConstants.methodDismissAppClipOverlay:
        throw DirectException(ModStatus.unsupported.code, 'not iOS');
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
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        if (serviceId == LinkingDirectConstants.serviceId) _subs.add(ctrl);
      },
      onCancel: () {
        if (_subs.remove(ctrl)) cancelCount += 1;
      },
    );
    return ctrl.stream;
  }

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: LinkingDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!ctrl.isClosed) ctrl.add(ev);
    }
  }

  void enqueueAndWake(String url) {
    pending.add(url);
    emitRaw(LinkingDirectConstants.eventUrlReceived, Uint8List(0));
  }

  Future<void> closeAll() async {
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      await ctrl.close();
    }
    _subs.clear();
  }
}

void main() {
  test('DartLinkingHost and default registry LinkingClient run in-process with zero FFI hop', () {
    final adapter = RecordingLinkingAdapter();
    final host = WebLinkingHost(adapter: adapter);
    host.deliverLaunchUrl('nvdemo://boot/1');
    host.handleIncomingUrl('nvdemo://inbox/2');
    host.registerDefault();
    try {
      final client = LinkingClient();
      expect(client.canOpenUrl('https://nativeview.dev'), isTrue);
      expect(client.canOpenUrl('javascript:alert(1)'), isFalse);
      client.openUrl('https://nativeview.dev/docs');
      expect(adapter.openedUrls, const <String>['https://nativeview.dev/docs']);
      expect(client.takePendingUrl(), 'nvdemo://boot/1');
      expect(client.takePendingUrl(), 'nvdemo://inbox/2');
      expect(client.takePendingUrl(), isNull);
      expect(client.isAppClip(), isFalse);

      expect(
        () => client.openUrl('javascript:alert(1)'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
      expect(
        () => client.presentAppClipOverlay(AppClipOverlayPosition.bottom),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
    } finally {
      NvServiceRegistry.unregisterProvider(LinkingDirectConstants.serviceId);
    }
  });

  test('LinkingClient over mock transport covers fan-out, pause/resume buffering, cancel, and malformed resilience', () async {
    final tx = _MockLinkingTransport();
    final client = LinkingClient.transport(tx);

    expect(client.canOpenUrl('https://nativeview.dev'), isTrue);
    client.openUrl('https://nativeview.dev');
    expect(tx.opened, const <String>['https://nativeview.dev']);

    var seenA = 0;
    var seenB = 0;
    final subA = client.urlReceived.listen((_) => seenA += 1);
    final subB = client.urlReceived.listen((_) => seenB += 1);
    expect(tx.activeSubscribers, 2);

    subB.pause();
    tx.emitRaw(LinkingDirectConstants.eventUrlReceived, Uint8List.fromList(<int>[0xFF]));
    tx.enqueueAndWake('nvdemo://1');
    tx.enqueueAndWake('nvdemo://2');
    await Future<void>.delayed(Duration.zero);

    expect(seenA, 2);
    expect(seenB, 0);
    expect(client.takePendingUrl(), 'nvdemo://1');
    expect(client.takePendingUrl(), 'nvdemo://2');

    await subA.cancel();
    expect(tx.activeSubscribers, 1);
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(seenB, 2);

    tx.enqueueAndWake('nvdemo://3');
    await Future<void>.delayed(Duration.zero);
    expect(seenA, 2);
    expect(seenB, 3);

    await subB.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 2);
    await tx.closeAll();
  });

  test('LinkingClient over live libnv_runtime NvRuntimeRouterTransport delivers sync calls, events, and stress', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final adapter = RecordingLinkingAdapter();
    final host = DartLinkingHost(adapter: adapter);
    host.handleIncomingUrl('nvdemo://live/dart');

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
        if (serviceId != LinkingDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          final surface = nvSurfaceToken();
          switch (methodId) {
            case LinkingDirectConstants.methodOpenUrl:
              host.openUrl(surface, nvDecodeRawStr(reqBytes));
              reply = Uint8List(0);
            case LinkingDirectConstants.methodCanOpenUrl:
              reply = (WireWriter()..putBool(host.canOpenUrl(surface, nvDecodeRawStr(reqBytes)))).toBytes();
            case LinkingDirectConstants.methodTakePendingUrl:
              reply = nvEncodeOptRawStr(host.takePendingUrl(surface));
            case LinkingDirectConstants.methodIsAppClip:
              reply = (WireWriter()..putBool(host.isAppClip(surface))).toBytes();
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

      final client = LinkingClient.transport(transport);
      expect(client.canOpenUrl('https://nativeview.dev'), isTrue);
      client.openUrl('https://nativeview.dev/live');
      expect(adapter.openedUrls, const <String>['https://nativeview.dev/live']);
      expect(client.takePendingUrl(), 'nvdemo://live/dart');

      var hits1 = 0;
      var hits2 = 0;
      final sub1 = client.urlReceived.listen((_) => hits1 += 1);
      final sub2 = client.urlReceived.listen((_) => hits2 += 1);

      session.pushHostEvent(
        LinkingDirectConstants.serviceId,
        LinkingDirectConstants.eventUrlReceived,
        Uint8List(0),
      );
      await Future<void>.delayed(Duration.zero);
      expect(hits1, 1);
      expect(hits2, 1);

      await sub1.cancel();
      session.pushHostEvent(
        LinkingDirectConstants.serviceId,
        LinkingDirectConstants.eventUrlReceived,
        Uint8List(0),
      );
      await Future<void>.delayed(Duration.zero);
      expect(hits1, 1);
      expect(hits2, 2);
      await sub2.cancel();

      // Rapid subscribe/cancel + live push stress loop.
      var stressHits = 0;
      for (var i = 0; i < 60; i++) {
        final s = client.urlReceived.listen((_) => stressHits += 1);
        session.pushHostEvent(
          LinkingDirectConstants.serviceId,
          LinkingDirectConstants.eventUrlReceived,
          Uint8List(0),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(stressHits, greaterThanOrEqualTo(60));
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
      host.dispose();
    }
  });
}
