import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_dart/ffi.dart';
import 'package:test/test.dart';

final class _MockSplashTransport implements NvServiceTransport {
  SplashState _state = SplashState.visible;
  int preventCalls = 0;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    expect(serviceId, SplashDirectConstants.serviceId);
    switch (methodId) {
      case SplashDirectConstants.methodPreventAutoHide:
        preventCalls += 1;
        return Uint8List(0);
      case SplashDirectConstants.methodHide:
        final r = WireReader(request);
        final exit = SplashExit.decodeWire(r);
        r.requireEnd();
        if (exit.kind == SplashExitKind.instant && exit.durationMs != 0) {
          throw DirectException(ModStatus.invalidArg.code, 'instant requires 0ms');
        }
        _state = SplashState.hidden;
        return Uint8List(0);
      case SplashDirectConstants.methodState:
        return Uint8List.fromList(<int>[_state.rawValue]);
      case SplashDirectConstants.methodMetrics:
        final w = WireWriter();
        SplashMetrics(
          visible: _state != SplashState.hidden,
          hasIconRect: true,
          iconX: 135,
          iconY: 362,
          iconWidth: 120,
          iconHeight: 120,
          viewportWidth: 390,
          viewportHeight: 844,
        ).encodeWire(w);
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
  }) =>
      Future<Uint8List>.error(DirectException(ModStatus.unsupported.code, 'sync-only'));

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('InMemorySplashAdapter and default registry SplashClient work in-process', () {
    final adapter = InMemorySplashAdapter(
      initialMetrics: const SplashMetrics(
        visible: true,
        hasIconRect: true,
        iconX: 135,
        iconY: 362,
        iconWidth: 120,
        iconHeight: 120,
        viewportWidth: 390,
        viewportHeight: 844,
      ),
    );
    adapter.registerDefault();

    final client = SplashClient();
    expect(client.state(), SplashState.visible);
    expect(client.metrics().visible, isTrue);
    expect(client.metrics().iconWidth, 120);

    client.preventAutoHide();
    expect(adapter.autoHidePrevented, isTrue);
    expect(adapter.onFirstFrame(), isFalse);

    expect(
      () => client.hideValue(const SplashExit(kind: SplashExitKind.instant, durationMs: 25, scaleX1000: 1000)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
    );

    client.hideFade(durationMs: 240);
    expect(client.state(), SplashState.hidden);
    expect(client.metrics().visible, isFalse);
  });

  test('SplashClient.transport over mock transport round-trips lifecycle and errors', () {
    final mock = _MockSplashTransport();
    final client = SplashClient.transport(mock);

    expect(client.state(), SplashState.visible);
    client.preventAutoHide();
    expect(mock.preventCalls, 1);
    expect(client.metrics().viewportWidth, closeTo(390, 0.5));

    expect(
      () => client.hideValue(const SplashExit(kind: SplashExitKind.instant, durationMs: 1, scaleX1000: 1000)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
    );

    client.hideScaleFade(durationMs: 240, scaleX1000: 1080);
    expect(client.state(), SplashState.hidden);
    expect(client.metrics().visible, isFalse);
  });

  test('SplashClient.transport over live libnv_runtime NvRuntimeRouterTransport round-trips', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final adapter = InMemorySplashAdapter(
      initialMetrics: const SplashMetrics(
        visible: true,
        hasIconRect: true,
        iconX: 135,
        iconY: 362,
        iconWidth: 120,
        iconHeight: 120,
        viewportWidth: 390,
        viewportHeight: 844,
      ),
    );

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
        if (serviceId != SplashDirectConstants.serviceId) return HostStatus.unsupported.code;
        final reqBytes = (request.len > 0 && request.ptr.address != 0)
            ? Uint8List.fromList(request.ptr.asTypedList(request.len))
            : Uint8List(0);
        try {
          late final Uint8List reply;
          switch (methodId) {
            case SplashDirectConstants.methodPreventAutoHide:
              adapter.preventAutoHide();
              reply = Uint8List(0);
            case SplashDirectConstants.methodHide:
              final r = WireReader(reqBytes);
              final exit = SplashExit.decodeWire(r);
              r.requireEnd();
              adapter.hide(exit);
              reply = Uint8List(0);
            case SplashDirectConstants.methodState:
              reply = Uint8List.fromList(<int>[adapter.state().rawValue]);
            case SplashDirectConstants.methodMetrics:
              final w = WireWriter();
              adapter.metrics().encodeWire(w);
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
        } catch (_) {
          return ModStatus.internalError.code;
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

      final client = SplashClient.transport(transport);
      expect(client.state(), SplashState.visible);
      client.preventAutoHide();
      expect(adapter.autoHidePrevented, isTrue);
      expect(client.metrics().visible, isTrue);
      expect(client.metrics().viewportWidth, closeTo(390, 0.5));

      expect(
        () => client.hideValue(const SplashExit(kind: SplashExitKind.instant, durationMs: 10, scaleX1000: 1000)),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'code', ModStatus.invalidArg.code)),
      );

      client.hideFade(durationMs: 240);
      expect(client.state(), SplashState.hidden);
      expect(client.metrics().visible, isFalse);
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
