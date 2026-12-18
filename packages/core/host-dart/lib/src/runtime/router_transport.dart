/// `dart:ffi` [NvServiceTransport] routing calls through `NvRuntimeApi.invokeHostService`,
/// `cancelHostRequest`, and `setHostEventCallback`.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../codec/key64.dart';
import '../ffi/native_heap.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import 'api.dart';
import 'direct_hybrid.dart';
import 'hybrid.dart';
import 'service_transport.dart';

const int _scratchCap = 4096;
const int _maxBufferRetries = 3;

int _nextDartOwnerTag = 1;

int _allocDartOwnerTag() {
  final tag = _nextDartOwnerTag;
  _nextDartOwnerTag = tag >= 0x7FFFFFFF ? 1 : tag + 1;
  return tag;
}

/// Maps a non-OK `NvHostStatus` to a `ModStatus` error code, preventing `NV_HOST_BUFFER_TOO_SMALL (-1)`
/// from colliding with `NV_MOD_ERR_MESSAGE (-1)`.
int _mapHostStatus(int rc) {
  if (rc == NvHostStatus.bufferTooSmall.code || rc >= 0) {
    return ModStatus.internalError.code;
  }
  return rc;
}

final class _PendingCall {
  _PendingCall(this.completer, this.ownedCtx, this.detachCancel);

  final Completer<Uint8List> completer;
  final ffi.Pointer<NvOwnedCallbackCtx> ownedCtx;
  void Function() detachCancel;
}

/// Native [NvServiceTransport] backed by a live [RuntimeApi] + `NvRuntimeHandle`.
///
/// Uses `nv_runtime_owned_{complete,event}_trampoline` so borrowed Rust `NvBufferSlice` payloads
/// are copied into owned native memory synchronously before `NativeCallable.listener` posts to
/// the Dart isolate, eliminating cross-thread UAF. Keeps reusable 4 KiB native scratch buffers for
/// zero `calloc`/`free` syscalls per steady-state call.
final class NvRuntimeRouterTransport implements NvServiceTransport, NvSchemaVerifyingTransport {
  NvRuntimeRouterTransport(this._api, this._handle, {int? ownerTag})
      : ownerTag = ownerTag ?? _allocDartOwnerTag() {
    _completeCallable = ffi.NativeCallable<NvHostInvokeCompleteNative>.listener(_onComplete)
      ..keepIsolateAlive = false;
    _eventCallable = ffi.NativeCallable<NvHostEventCallbackNative>.listener(_onEvent)
      ..keepIsolateAlive = false;
    _reqScratch = NativeHeap.zeroed<ffi.Uint8>(_scratchCap);
    _outScratch = NativeHeap.zeroed<ffi.Uint8>(_scratchCap);
    _outLenScratch = NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>());
    _outReqIdScratch = NativeHeap.zeroed<ffi.Uint64>(ffi.sizeOf<ffi.Uint64>());
    _eventCtx = NativeHeap.zeroed<NvOwnedCallbackCtx>(ffi.sizeOf<NvOwnedCallbackCtx>());
    _eventCtx.ref
      ..innerCb = _eventCallable.nativeFunction.cast()
      ..innerCtx = ffi.nullptr;
  }

  final RuntimeApi _api;
  final ffi.Pointer<ffi.Void> _handle;
  final int ownerTag;

  late final ffi.NativeCallable<NvHostInvokeCompleteNative> _completeCallable;
  late final ffi.NativeCallable<NvHostEventCallbackNative> _eventCallable;
  late final ffi.Pointer<ffi.Uint8> _reqScratch;
  late final ffi.Pointer<ffi.Uint8> _outScratch;
  late final ffi.Pointer<ffi.Size> _outLenScratch;
  late final ffi.Pointer<ffi.Uint64> _outReqIdScratch;
  late final ffi.Pointer<NvOwnedCallbackCtx> _eventCtx;

  final Map<int, _PendingCall> _pending = <int, _PendingCall>{};
  final Map<int, List<StreamController<NvRawHostEvent>>> _eventStreams =
      <int, List<StreamController<NvRawHostEvent>>>{};
  final Map<int, Map<int, NvRawHostEvent>> _retained = <int, Map<int, NvRawHostEvent>>{};
  final Map<int, Key64> _verifiedSchemas = <int, Key64>{};
  int _nextCtxId = 1;
  bool _eventCallbackInstalled = false;
  bool _closed = false;

  Uint8List _takeOwnedBytes(NvOwnedBuf payload) {
    if (payload.len <= 0 || payload.ptr == ffi.nullptr) {
      if (payload.release != ffi.nullptr) {
        _api.releaseBuf(payload);
      }
      return Uint8List(0);
    }
    if (payload.release != ffi.nullptr) {
      // Zero-copy external typed data backed directly by Rust's NvOwnedBuf allocation.
      // Dart's GC invokes `payload.release(payload.releaseCtx)` (1-arg NativeFinalizerFunction)
      // with zero memcpy and zero wrapper allocations.
      return payload.ptr.asTypedList(
        payload.len,
        finalizer: payload.release.cast<ffi.NativeFinalizerFunction>(),
        token: payload.releaseCtx,
      );
    }
    return Uint8List.fromList(payload.ptr.asTypedList(payload.len));
  }

  void _onComplete(ffi.Pointer<ffi.Void> ctx, int reqId, int status, NvOwnedBuf payload) {
    final bytes = _takeOwnedBytes(payload);
    final call = _pending.remove(ctx.address);
    if (call == null) return;
    NativeHeap.free(call.ownedCtx);
    call.detachCancel();
    if (call.completer.isCompleted) return;
    if (status == HostStatus.ok.code) {
      call.completer.complete(bytes);
    } else {
      call.completer.completeError(DirectException(_mapHostStatus(status), 'host async call failed: $status'));
    }
  }

  void _onEvent(ffi.Pointer<ffi.Void> ctx, int serviceId, int eventId, int flags, NvOwnedBuf payload) {
    final bytes = _takeOwnedBytes(payload);
    final ev = NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes);
    if ((flags & nvDirectEventFlagRetained) != 0) {
      _retained.putIfAbsent(serviceId, () => <int, NvRawHostEvent>{})[eventId] = ev;
    }
    final list = _eventStreams[serviceId];
    if (list == null || list.isEmpty) return;
    for (final ctrl in List<StreamController<NvRawHostEvent>>.of(list)) {
      if (!ctrl.isClosed) ctrl.add(ev);
    }
  }

  Uint8List _retryBufferTooSmall(int serviceId, int methodId, NvBufferSlice reqSlice) {
    for (var attempt = 0; attempt < _maxBufferRetries; attempt++) {
      final need = _outLenScratch.value;
      if (need <= 0) {
        throw DirectException(ModStatus.internalError.code, 'invalid reply size: $need');
      }
      final bigBuf = NativeHeap.zeroed<ffi.Uint8>(need);
      try {
        final rc = _api.invokeHostService(
          _handle, ownerTag, serviceId, methodId, reqSlice,
          bigBuf, need, _outLenScratch, ffi.nullptr, ffi.nullptr, ffi.nullptr,
        );
        if (rc == HostStatus.ok.code) {
          final len = _outLenScratch.value;
          return len == 0 ? Uint8List(0) : Uint8List.fromList(bigBuf.asTypedList(len));
        }
        if (rc != HostStatus.bufferTooSmall.code) {
          throw DirectException(_mapHostStatus(rc), 'invokeHostService retry failed: $rc');
        }
      } finally {
        NativeHeap.free(bigBuf);
      }
    }
    throw DirectException(ModStatus.internalError.code, 'invokeHostService exceeded buffer resize retries');
  }

  @override
  void verifySchema(int serviceId, Key64 schemaHash, String serviceName) {
    if (_closed) return;
    if (_verifiedSchemas[serviceId] == schemaHash) return;
    final nameBytes = utf8.encode(serviceName);
    final req = Uint8List(8 + nameBytes.length);
    final bd = ByteData.sublistView(req);
    bd.setUint32(0, schemaHash.lo, Endian.little);
    bd.setUint32(4, schemaHash.hi, Endian.little);
    req.setAll(8, nameBytes);
    final useScratch = req.length <= _scratchCap;
    final reqPtr = useScratch ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(req.length);
    try {
      reqPtr.asTypedList(req.length).setAll(0, req);
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = req.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, nvHostMethodVerifySchema, reqSlice,
        _outScratch, _scratchCap, _outLenScratch, ffi.nullptr, ffi.nullptr, ffi.nullptr,
      );
      if (rc == NvHostStatus.schemaMismatch.code) {
        final len = _outLenScratch.value;
        final msg = len > 0
            ? utf8.decode(_outScratch.asTypedList(len), allowMalformed: true)
            : 'service schema mismatch: $rc';
        throw DirectException(ModStatus.schemaMismatch.code, msg);
      }
      if (rc == NvHostStatus.ok.code) {
        _verifiedSchemas[serviceId] = schemaHash;
      }
    } finally {
      if (!useScratch) NativeHeap.free(reqPtr);
    }
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (_closed) {
      throw DirectException(ModStatus.cancelled.code, 'transport closed');
    }
    final useScratch = request.length <= _scratchCap;
    final reqPtr = request.isEmpty
        ? ffi.nullptr.cast<ffi.Uint8>()
        : (useScratch ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(request.length));
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        _outScratch, _scratchCap, _outLenScratch, ffi.nullptr, ffi.nullptr, ffi.nullptr,
      );
      if (rc == NvHostStatus.ok.code) {
        final len = _outLenScratch.value;
        return len == 0 ? Uint8List(0) : Uint8List.fromList(_outScratch.asTypedList(len));
      }
      if (rc == NvHostStatus.bufferTooSmall.code) {
        return _retryBufferTooSmall(serviceId, methodId, reqSlice);
      }
      if (rc == NvHostStatus.schemaMismatch.code) {
        final len = _outLenScratch.value;
        final msg = len > 0
            ? utf8.decode(_outScratch.asTypedList(len), allowMalformed: true)
            : 'invokeHostService failed: $rc';
        throw DirectException(ModStatus.schemaMismatch.code, msg);
      }
      throw DirectException(_mapHostStatus(rc), 'invokeHostService failed: $rc');
    } finally {
      if (!useScratch) NativeHeap.free(reqPtr);
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) {
    if (_closed || (cancelToken?.isCancelled ?? false)) {
      return Future<Uint8List>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final completer = Completer<Uint8List>();
    final ctxId = _nextCtxId++;
    final ownedCtx = NativeHeap.zeroed<NvOwnedCallbackCtx>(ffi.sizeOf<NvOwnedCallbackCtx>());
    ownedCtx.ref
      ..innerCb = _completeCallable.nativeFunction.cast()
      ..innerCtx = ffi.Pointer<ffi.Void>.fromAddress(ctxId);
    final call = _PendingCall(completer, ownedCtx, () {});
    _pending[ctxId] = call;

    final useScratch = request.length <= _scratchCap;
    final reqPtr = request.isEmpty
        ? ffi.nullptr.cast<ffi.Uint8>()
        : (useScratch ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(request.length));
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        _outScratch, _scratchCap, _outLenScratch, _outReqIdScratch,
        _api.ownedCompleteTrampoline, ownedCtx.cast(),
      );
      if (rc == HostStatus.pending.code) {
        final reqId = _outReqIdScratch.value;
        if (cancelToken != null && reqId != 0) {
          call.detachCancel = cancelToken.onCancel(() {
            if (!_closed) {
              _api.cancelHostRequest(_handle, ownerTag, reqId);
            }
          });
        }
        return completer.future;
      }
      final removed = _pending.remove(ctxId);
      if (removed == null) return completer.future;
      NativeHeap.free(removed.ownedCtx);
      if (removed.completer.isCompleted) return completer.future;
      if (rc == HostStatus.ok.code) {
        final len = _outLenScratch.value;
        removed.completer.complete(
          len == 0 ? Uint8List(0) : Uint8List.fromList(_outScratch.asTypedList(len)),
        );
      } else if (rc == HostStatus.bufferTooSmall.code) {
        try {
          removed.completer.complete(_retryBufferTooSmall(serviceId, methodId, reqSlice));
        } on DirectException catch (e) {
          removed.completer.completeError(e);
        }
      } else {
        removed.completer.completeError(DirectException(_mapHostStatus(rc), 'invokeHostService failed: $rc'));
      }
      return completer.future;
    } finally {
      if (!useScratch) NativeHeap.free(reqPtr);
    }
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        if (_closed) {
          ctrl.close();
          return;
        }
        final list = _eventStreams.putIfAbsent(serviceId, () => <StreamController<NvRawHostEvent>>[]);
        list.add(ctrl);
        if (!_eventCallbackInstalled) {
          _eventCallbackInstalled = true;
          _api.setHostEventCallback(_handle, _api.ownedEventTrampoline, _eventCtx.cast());
        } else {
          final cached = _retained[serviceId];
          if (cached != null) {
            for (final ev in cached.values) {
              if (!ctrl.isClosed) ctrl.add(ev);
            }
          }
        }
      },
      onCancel: () {
        final list = _eventStreams[serviceId];
        list?.remove(ctrl);
        if (list != null && list.isEmpty) {
          _eventStreams.remove(serviceId);
        }
        if (_eventStreams.isEmpty && _eventCallbackInstalled) {
          _eventCallbackInstalled = false;
          _retained.clear();
          _api.setHostEventCallback(_handle, ffi.nullptr, ffi.nullptr);
        }
      },
    );
    return ctrl.stream;
  }

  /// Cancels every in-flight request for [ownerTag], clears the event observer, and frees scratch.
  void dispose() {
    if (_closed) return;
    _closed = true;
    if (_eventCallbackInstalled) {
      _eventCallbackInstalled = false;
      _api.setHostEventCallback(_handle, ffi.nullptr, ffi.nullptr);
    }
    if (ownerTag != 0) {
      _api.cancelHostRequest(_handle, ownerTag, 0);
    }
    for (final call in _pending.values) {
      call.detachCancel();
      NativeHeap.free(call.ownedCtx);
      if (!call.completer.isCompleted) {
        call.completer.completeError(DirectException(ModStatus.cancelled.code, 'transport disposed'));
      }
    }
    _pending.clear();
    for (final list in _eventStreams.values) {
      for (final ctrl in list) {
        ctrl.close();
      }
    }
    _eventStreams.clear();
    _retained.clear();
    NativeHeap.free(_reqScratch);
    NativeHeap.free(_outScratch);
    NativeHeap.free(_outLenScratch);
    NativeHeap.free(_outReqIdScratch);
    NativeHeap.free(_eventCtx);
    _completeCallable.close();
    _eventCallable.close();
  }
}
