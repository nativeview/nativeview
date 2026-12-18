// Live `libnv_runtime` end-to-end verification of [NvRuntimeRouterTransport]:
// - sync empty / 15 B / 16 KiB (> 4 KiB scratch resize)
// - error propagation & exhausted `NV_HOST_BUFFER_TOO_SMALL` -> `ModStatus.internalError` (Finding 8)
// - re-entrant host callback invoking nested service through `NvRuntimeRouterTransport.invokeSync`
// - cross-thread (background Dart `Isolate`) async completion with non-empty 128 B payload
//   proving `nv_runtime_owned_complete_trampoline` + `NativeCallable.listener` zero-UAF (Finding 1)
// - 100-iteration `NvCancelToken` cancel-vs-complete stress race
// - push event with non-empty payload via `nv_runtime_owned_event_trampoline`.
import 'dart:async';
import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:isolate';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

const int _kSvcTest = 0x5231;
const int _kSvcNested = 0x5232;
const int _kMethodEcho = 1;
const int _kMethodAsync = 2;
const int _kMethodDenied = 3;
const int _kMethodAlwaysTooSmall = 4;
const int _kMethodReentrant = 5;

Future<void> _completeOnWorkerThread(
  String libPath,
  int handleAddr,
  int reqId,
  int status,
  Uint8List payload,
) async {
  await Isolate.run(() {
    final workerApi = RuntimeApi.open(libPath);
    final ptr = payload.isEmpty ? ffi.nullptr.cast<ffi.Uint8>() : NativeHeap.zeroed<ffi.Uint8>(payload.length);
    try {
      if (payload.isNotEmpty) {
        ptr.asTypedList(payload.length).setAll(0, payload);
      }
      final slice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = ptr
        ..len = payload.length;
      workerApi.completeHostRequest(ffi.Pointer<ffi.Void>.fromAddress(handleAddr), reqId, status, slice);
    } finally {
      if (payload.isNotEmpty) NativeHeap.free(ptr);
    }
  });
}

Future<void> runRouterTransportFfi(Check c, RuntimeApi api, String libPath) async {
  final cfg = NativeHeap.zeroed<NvRuntimeConfig>(ffi.sizeOf<NvRuntimeConfig>());
  late final ffi.Pointer<ffi.Void> handle;
  try {
    cfg.ref
      ..surfaceId = 91
      ..width = 320
      ..height = 240
      ..scaleFactor = 1;
    handle = api.create(cfg);
  } finally {
    NativeHeap.free(cfg);
  }
  c.that(handle.address != 0, 'router transport suite created live runtime handle');

  final router = NvRuntimeRouterTransport(api, handle, ownerTag: 301);
  var lastPendingId = 0;
  var nestedCalls = 0;

  int hostInvoke(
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
    final reqBytes = (request.len > 0 && request.ptr.address != 0)
        ? Uint8List.fromList(request.ptr.asTypedList(request.len))
        : Uint8List(0);
    if (serviceId == _kSvcNested && methodId == _kMethodEcho) {
      nestedCalls += 1;
      if (outLen.address != 0) outLen.value = reqBytes.length;
      if (reqBytes.length > outCap) return HostStatus.bufferTooSmall.code;
      if (reqBytes.isNotEmpty && outBuf.address != 0) {
        outBuf.asTypedList(reqBytes.length).setAll(0, reqBytes);
      }
      return HostStatus.ok.code;
    }
    if (serviceId != _kSvcTest) return HostStatus.unsupported.code;
    switch (methodId) {
      case _kMethodEcho:
        if (outLen.address != 0) outLen.value = reqBytes.length;
        if (reqBytes.length > outCap) return HostStatus.bufferTooSmall.code;
        if (reqBytes.isNotEmpty && outBuf.address != 0) {
          outBuf.asTypedList(reqBytes.length).setAll(0, reqBytes);
        }
        return HostStatus.ok.code;
      case _kMethodAsync:
        lastPendingId = requestId;
        return HostStatus.pending.code;
      case _kMethodDenied:
        return HostStatus.permissionDenied.code;
      case _kMethodAlwaysTooSmall:
        if (outLen.address != 0) outLen.value = outCap + 64;
        return HostStatus.bufferTooSmall.code;
      case _kMethodReentrant:
        final ping = Uint8List.fromList(utf8.encode('dart-nested-ping'));
        final reply = router.invokeSync(_kSvcNested, _kMethodEcho, ping);
        if (outLen.address != 0) outLen.value = reply.length;
        if (reply.length > outCap) return HostStatus.bufferTooSmall.code;
        if (reply.isNotEmpty && outBuf.address != 0) {
          outBuf.asTypedList(reply.length).setAll(0, reply);
        }
        return HostStatus.ok.code;
      default:
        return HostStatus.unsupported.code;
    }
  }

  final invokeCallable = ffi.NativeCallable<NvHostInvokeNative>.isolateLocal(
    hostInvoke,
    exceptionalReturn: -8, // HostStatus.internalError
  );
  final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
  try {
    hcb.ref
      ..hostCtx = ffi.nullptr
      ..invoke = invokeCallable.nativeFunction
      ..channelPublish = ffi.nullptr;
    api.check(api.setHostCallbacks(handle, hcb), 'router suite set_host_callbacks');

    // 1. Sync echo: empty, 15 B, and 16 KiB (> 4 KiB scratch resize).
    c.eq(router.invokeSync(_kSvcTest, _kMethodEcho, Uint8List(0)).length, 0, 'router sync empty echo');
    final s15 = Uint8List.fromList(utf8.encode('dart-echo-hello'));
    c.eq(utf8.decode(router.invokeSync(_kSvcTest, _kMethodEcho, s15)), 'dart-echo-hello', 'router sync 15B echo');
    final b16k = Uint8List.fromList(List<int>.generate(16 * 1024, (i) => (i * 31 + 5) & 0xFF));
    final r16k = router.invokeSync(_kSvcTest, _kMethodEcho, b16k);
    c.eq(r16k.length, b16k.length, 'router sync 16KiB resize length');
    var match16k = true;
    for (var i = 0; i < b16k.length; i++) {
      if (r16k[i] != b16k[i]) {
        match16k = false;
        break;
      }
    }
    c.that(match16k, 'router sync 16KiB payload byte-exact');

    // 2. Error propagation & Finding 8 regression (exhausted BufferTooSmall -> ModStatus.internalError).
    final denied = c.throwsA<DirectException>(
      () => router.invokeSync(_kSvcTest, _kMethodDenied, Uint8List(0)),
      'router sync permission denied',
    );
    if (denied != null) {
      c.eq(denied.statusCode, ModStatus.permissionDenied.code, 'router permissionDenied status');
    }
    final exhausted = c.throwsA<DirectException>(
      () => router.invokeSync(_kSvcTest, _kMethodAlwaysTooSmall, Uint8List(0)),
      'router exhausted BufferTooSmall',
    );
    if (exhausted != null) {
      c.eq(exhausted.statusCode, ModStatus.internalError.code, 'exhausted BufferTooSmall maps to internalError');
      c.that(exhausted.statusCode != ModStatus.errMessage.code, 'BufferTooSmall does not collide with errMessage');
    }

    // 3. Re-entrant host callback invoking nested service via router.invokeSync.
    final nested = router.invokeSync(_kSvcTest, _kMethodReentrant, Uint8List(0));
    c.eq(utf8.decode(nested), 'dart-nested-ping', 'router re-entrant host callback succeeds');
    c.eq(nestedCalls, 1, 'nested service invoked once');

    // 4. Finding 1 regression: cross-thread (background Isolate) async completion with 128-byte payload.
    lastPendingId = 0;
    final asyncFuture = router.invokeAsync(_kSvcTest, _kMethodAsync, Uint8List(0));
    final pendingId = lastPendingId;
    c.that(pendingId != 0, 'router async returned non-zero pending requestId');
    final payload128 = Uint8List.fromList(List<int>.generate(128, (i) => (i * 7 + 3) & 0xFF));
    await _completeOnWorkerThread(libPath, handle.address, pendingId, HostStatus.ok.code, payload128);
    final asyncReply = await asyncFuture;
    c.eq(asyncReply.length, 128, 'cross-thread owned trampoline reply length');
    var match128 = true;
    for (var i = 0; i < 128; i++) {
      if (asyncReply[i] != payload128[i]) {
        match128 = false;
        break;
      }
    }
    c.that(match128, 'cross-thread owned trampoline payload byte-exact (no UAF)');

    // 5. 100-iteration concurrent cancel-vs-complete stress race (must settle cleanly every time).
    final tinyPayload = Uint8List.fromList(const <int>[1, 2, 3, 4, 5]);
    var settled = 0;
    for (var i = 0; i < 100; i++) {
      lastPendingId = 0;
      final token = NvCancelToken();
      final f = router.invokeAsync(_kSvcTest, _kMethodAsync, Uint8List(0), cancelToken: token);
      final reqId = lastPendingId;
      c.that(reqId != 0, 'stress iter $i pending reqId');
      final workerDone = _completeOnWorkerThread(libPath, handle.address, reqId, HostStatus.ok.code, tinyPayload);
      token.cancel();
      try {
        await f;
        settled += 1;
      } on DirectException {
        settled += 1;
      }
      await workerDone;
    }
    c.eq(settled, 100, '100-iteration Dart cancel-vs-complete stress settled cleanly');

    // 6. Non-empty push event via `nv_runtime_owned_event_trampoline` (Finding 1).
    final evCompleter = Completer<NvRawHostEvent>();
    final sub = router.events(_kSvcTest).listen((ev) {
      if (!evCompleter.isCompleted) evCompleter.complete(ev);
    });
    final evPayload = Uint8List.fromList(utf8.encode('dart-owned-event-payload'));
    final evPtr = NativeHeap.zeroed<ffi.Uint8>(evPayload.length);
    try {
      evPtr.asTypedList(evPayload.length).setAll(0, evPayload);
      final evSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = evPtr
        ..len = evPayload.length;
      api.check(api.pushHostEvent(handle, _kSvcTest, 7, evSlice), 'push_host_event');
    } finally {
      NativeHeap.free(evPtr);
    }
    final gotEv = await evCompleter.future.timeout(const Duration(seconds: 2));
    c.eq(gotEv.serviceId, _kSvcTest, 'owned event serviceId');
    c.eq(gotEv.eventId, 7, 'owned event eventId');
    c.eq(utf8.decode(gotEv.payload), 'dart-owned-event-payload', 'owned event payload byte-exact');
    await sub.cancel();
  } finally {
    router.dispose();
    api.setHostCallbacks(handle, ffi.nullptr);
    api.destroy(handle);
    NativeHeap.free(hcb);
    invokeCallable.close();
  }
}
