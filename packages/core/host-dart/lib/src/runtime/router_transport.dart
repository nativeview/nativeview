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
  _PendingCall(this.onComplete, this.onError, this.detachCancel);

  final void Function(NvOwnedBuf payload) onComplete;
  final void Function(DirectException err) onError;
  void Function() detachCancel;
}

/// Native [NvServiceTransport] backed by a live [RuntimeApi] + `NvRuntimeHandle`.
///
/// Uses `nv_runtime_owned_{complete,event}_trampoline` transferring ownership via `NvOwnedBuf`
/// (`NvSharedBytes` / `Box<Vec<u8>>`) with zero memcpy and a single transport-owned callback
/// context (0 `calloc`/`free` per steady-state sync/async call). Guards reusable 4 KiB native
/// scratch buffers against re-entrant host callbacks, and drains cross-thread Rust callbacks
/// before deferring `NativeCallable.close()` so `dispose()` never UAFs or leaks queued buffers.
final class NvRuntimeRouterTransport implements NvDirectDecodeTransport, NvSchemaVerifyingTransport {
  NvRuntimeRouterTransport(this._api, this._handle, {int? ownerTag, void Function()? onDispose})
      : ownerTag = ownerTag ?? _allocDartOwnerTag(),
        _onDispose = onDispose {
    _completeCallable = ffi.NativeCallable<NvHostInvokeCompleteNative>.listener(_onComplete)
      ..keepIsolateAlive = false;
    _eventCallable = ffi.NativeCallable<NvHostEventCallbackNative>.listener(_onEvent)
      ..keepIsolateAlive = false;
    _reqScratch = NativeHeap.zeroed<ffi.Uint8>(_scratchCap);
    _outScratch = NativeHeap.zeroed<ffi.Uint8>(_scratchCap);
    _outLenScratch = NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>());
    _outReqIdScratch = NativeHeap.zeroed<ffi.Uint64>(ffi.sizeOf<ffi.Uint64>());
    _completeCtx = NativeHeap.zeroed<NvOwnedCallbackCtx>(ffi.sizeOf<NvOwnedCallbackCtx>());
    _completeCtx.ref
      ..innerCb = _completeCallable.nativeFunction.cast()
      ..innerCtx = ffi.nullptr;
    _eventCtx = NativeHeap.zeroed<NvOwnedCallbackCtx>(ffi.sizeOf<NvOwnedCallbackCtx>());
    _eventCtx.ref
      ..innerCb = _eventCallable.nativeFunction.cast()
      ..innerCtx = ffi.nullptr;
  }

  final RuntimeApi _api;
  final ffi.Pointer<ffi.Void> _handle;
  final int ownerTag;
  final void Function()? _onDispose;

  late final ffi.NativeCallable<NvHostInvokeCompleteNative> _completeCallable;
  late final ffi.NativeCallable<NvHostEventCallbackNative> _eventCallable;
  late final ffi.Pointer<ffi.Uint8> _reqScratch;
  late final ffi.Pointer<ffi.Uint8> _outScratch;
  late final ffi.Pointer<ffi.Size> _outLenScratch;
  late final ffi.Pointer<ffi.Uint64> _outReqIdScratch;
  late final ffi.Pointer<NvOwnedCallbackCtx> _completeCtx;
  late final ffi.Pointer<NvOwnedCallbackCtx> _eventCtx;

  final Map<int, _PendingCall> _pending = <int, _PendingCall>{};
  final Map<int, List<StreamController<NvRawHostEvent>>> _eventStreams =
      <int, List<StreamController<NvRawHostEvent>>>{};
  final Map<int, Map<int, NvRawHostEvent>> _retained = <int, Map<int, NvRawHostEvent>>{};
  final Map<int, Key64> _verifiedSchemas = <int, Key64>{};
  bool _scratchInUse = false;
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

  void _releaseOwned(NvOwnedBuf payload) {
    if (payload.release != ffi.nullptr) {
      _api.releaseBuf(payload);
    }
  }

  void _onComplete(ffi.Pointer<ffi.Void> ctx, int reqId, int status, NvOwnedBuf payload) {
    if (_closed) {
      _releaseOwned(payload);
      return;
    }
    final call = _pending.remove(reqId);
    if (_pending.isEmpty) {
      _completeCallable.keepIsolateAlive = false;
    }
    if (call == null) {
      _releaseOwned(payload);
      return;
    }
    call.detachCancel();
    if (status == NvHostStatus.ok.code) {
      call.onComplete(payload);
    } else {
      _releaseOwned(payload);
      call.onError(DirectException(_mapHostStatus(status), 'host async call failed: $status'));
    }
  }

  void _onEvent(ffi.Pointer<ffi.Void> ctx, int serviceId, int eventId, int flags, NvOwnedBuf payload) {
    if (_closed) {
      _releaseOwned(payload);
      return;
    }
    final isRetained = (flags & nvDirectEventFlagRetained) != 0;
    final list = _eventStreams[serviceId];
    if (!isRetained && (list == null || list.isEmpty)) {
      _releaseOwned(payload);
      return;
    }
    final bytes = _takeOwnedBytes(payload);
    final ev = NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes);
    if (isRetained) {
      _retained.putIfAbsent(serviceId, () => <int, NvRawHostEvent>{})[eventId] = ev;
    }
    if (list == null || list.isEmpty) return;
    if (list.length == 1) {
      final ctrl = list[0];
      if (!ctrl.isClosed) ctrl.add(ev);
    } else {
      for (final ctrl in List<StreamController<NvRawHostEvent>>.of(list)) {
        if (!ctrl.isClosed) ctrl.add(ev);
      }
    }
  }

  T _retryBufferTooSmallDecoded<T>(
    int serviceId,
    int methodId,
    NvBufferSlice reqSlice,
    int initialNeed,
    ffi.Pointer<ffi.Size> outLenPtr,
    T Function(Uint8List view, bool borrowed) decode,
  ) {
    var need = initialNeed;
    for (var attempt = 0; attempt < _maxBufferRetries; attempt++) {
      if (need <= 0) {
        throw DirectException(ModStatus.internalError.code, 'invalid reply size: $need');
      }
      final bigBuf = NativeHeap.zeroed<ffi.Uint8>(need);
      try {
        final rc = _api.invokeHostService(
          _handle, ownerTag, serviceId, methodId, reqSlice,
          bigBuf, need, outLenPtr, ffi.nullptr, ffi.nullptr, ffi.nullptr,
        );
        if (rc == NvHostStatus.ok.code) {
          final len = outLenPtr.value;
          return decode(len == 0 ? Uint8List(0) : bigBuf.asTypedList(len), true);
        }
        if (rc != NvHostStatus.bufferTooSmall.code) {
          throw DirectException(_mapHostStatus(rc), 'invokeHostService retry failed: $rc');
        }
        need = outLenPtr.value;
      } finally {
        NativeHeap.free(bigBuf);
      }
    }
    throw DirectException(ModStatus.internalError.code, 'invokeHostService exceeded buffer resize retries');
  }

  static Uint8List _copyBorrowed(Uint8List view, bool borrowed) =>
      view.isEmpty ? Uint8List(0) : (borrowed ? Uint8List.fromList(view) : view);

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
    final reentrant = _scratchInUse;
    if (!reentrant) _scratchInUse = true;
    final useScratch = !reentrant && req.length <= _scratchCap;
    final reqPtr = useScratch ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(req.length);
    final outPtr = reentrant ? NativeHeap.zeroed<ffi.Uint8>(_scratchCap) : _outScratch;
    final outLenPtr = reentrant ? NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>()) : _outLenScratch;
    try {
      reqPtr.asTypedList(req.length).setAll(0, req);
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = req.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, nvHostMethodVerifySchema, reqSlice,
        outPtr, _scratchCap, outLenPtr, ffi.nullptr, ffi.nullptr, ffi.nullptr,
      );
      if (rc == NvHostStatus.schemaMismatch.code) {
        final len = outLenPtr.value;
        final msg = len > 0
            ? utf8.decode(outPtr.asTypedList(len), allowMalformed: true)
            : 'service schema mismatch: $rc';
        throw DirectException(ModStatus.schemaMismatch.code, msg);
      }
      if (rc == NvHostStatus.ok.code) {
        _verifiedSchemas[serviceId] = schemaHash;
      }
    } finally {
      if (!useScratch) NativeHeap.free(reqPtr);
      if (reentrant) {
        NativeHeap.free(outPtr);
        NativeHeap.free(outLenPtr);
      } else {
        _scratchInUse = false;
      }
    }
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) =>
      invokeSyncDecoded<Uint8List>(serviceId, methodId, request, _copyBorrowed);

  @override
  T invokeSyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode,
  ) {
    if (_closed) {
      throw DirectException(ModStatus.cancelled.code, 'transport closed');
    }
    final reentrant = _scratchInUse;
    if (!reentrant) _scratchInUse = true;
    final useScratchReq = !reentrant && request.length <= _scratchCap;
    final reqPtr = request.isEmpty
        ? ffi.nullptr.cast<ffi.Uint8>()
        : (useScratchReq ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(request.length));
    final outPtr = reentrant ? NativeHeap.zeroed<ffi.Uint8>(_scratchCap) : _outScratch;
    final outLenPtr = reentrant ? NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>()) : _outLenScratch;
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setRange(0, request.length, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        outPtr, _scratchCap, outLenPtr, ffi.nullptr, ffi.nullptr, ffi.nullptr,
      );
      if (rc == NvHostStatus.ok.code) {
        final len = outLenPtr.value;
        return decode(len == 0 ? Uint8List(0) : outPtr.asTypedList(len), true);
      }
      if (rc == NvHostStatus.bufferTooSmall.code) {
        return _retryBufferTooSmallDecoded(
          serviceId, methodId, reqSlice, outLenPtr.value, outLenPtr, decode,
        );
      }
      if (rc == NvHostStatus.schemaMismatch.code) {
        final len = outLenPtr.value;
        final msg = len > 0
            ? utf8.decode(outPtr.asTypedList(len), allowMalformed: true)
            : 'invokeHostService failed: $rc';
        throw DirectException(ModStatus.schemaMismatch.code, msg);
      }
      throw DirectException(_mapHostStatus(rc), 'invokeHostService failed: $rc');
    } finally {
      if (!useScratchReq && request.isNotEmpty) NativeHeap.free(reqPtr);
      if (reentrant) {
        NativeHeap.free(outPtr);
        NativeHeap.free(outLenPtr);
      } else {
        _scratchInUse = false;
      }
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) =>
      invokeAsyncDecoded<Uint8List>(
        serviceId,
        methodId,
        request,
        _copyBorrowed,
        cancelToken: cancelToken,
        releaseAfterDecode: false,
      );

  @override
  Future<T> invokeAsyncDecoded<T>(
    int serviceId,
    int methodId,
    Uint8List request,
    T Function(Uint8List view, bool borrowed) decode, {
    NvCancelToken? cancelToken,
    bool releaseAfterDecode = true,
  }) {
    if (_closed || (cancelToken?.isCancelled ?? false)) {
      return Future<T>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final completer = Completer<T>();
    final reentrant = _scratchInUse;
    if (!reentrant) _scratchInUse = true;
    final useScratchReq = !reentrant && request.length <= _scratchCap;
    final reqPtr = request.isEmpty
        ? ffi.nullptr.cast<ffi.Uint8>()
        : (useScratchReq ? _reqScratch : NativeHeap.zeroed<ffi.Uint8>(request.length));
    final outPtr = reentrant ? NativeHeap.zeroed<ffi.Uint8>(_scratchCap) : _outScratch;
    final outLenPtr = reentrant ? NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>()) : _outLenScratch;
    final outReqIdPtr = reentrant ? NativeHeap.zeroed<ffi.Uint64>(ffi.sizeOf<ffi.Uint64>()) : _outReqIdScratch;
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setRange(0, request.length, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        outPtr, _scratchCap, outLenPtr, outReqIdPtr,
        _api.ownedCompleteTrampoline, _completeCtx.cast(),
      );
      if (rc == NvHostStatus.pending.code) {
        final reqId = outReqIdPtr.value;
        // NativeCallable.listener posts to the Dart isolate event loop, so `_onComplete` cannot
        // run before this synchronous method returns — registering `_pending[reqId]` here is race-free.
        final call = _PendingCall(
          (NvOwnedBuf payload) {
            if (completer.isCompleted) {
              _releaseOwned(payload);
              return;
            }
            if (releaseAfterDecode) {
              try {
                final view = (payload.len <= 0 || payload.ptr == ffi.nullptr)
                    ? Uint8List(0)
                    : payload.ptr.asTypedList(payload.len);
                completer.complete(decode(view, true));
              } on Object catch (err, st) {
                if (!completer.isCompleted) completer.completeError(err, st);
              } finally {
                _releaseOwned(payload);
              }
            } else {
              final owned = _takeOwnedBytes(payload);
              try {
                completer.complete(decode(owned, false));
              } on Object catch (err, st) {
                if (!completer.isCompleted) completer.completeError(err, st);
              }
            }
          },
          (DirectException err) {
            if (!completer.isCompleted) completer.completeError(err);
          },
          () {},
        );
        _pending[reqId] = call;
        _completeCallable.keepIsolateAlive = true;
        if (cancelToken != null && reqId != 0) {
          call.detachCancel = cancelToken.onCancel(() {
            if (!_closed) {
              _api.cancelHostRequest(_handle, ownerTag, reqId);
            }
          });
        }
        return completer.future;
      }
      if (rc == NvHostStatus.ok.code) {
        final len = outLenPtr.value;
        try {
          completer.complete(decode(len == 0 ? Uint8List(0) : outPtr.asTypedList(len), true));
        } on Object catch (err, st) {
          completer.completeError(err, st);
        }
      } else if (rc == NvHostStatus.bufferTooSmall.code) {
        try {
          completer.complete(_retryBufferTooSmallDecoded(
            serviceId, methodId, reqSlice, outLenPtr.value, outLenPtr, decode,
          ));
        } on Object catch (err, st) {
          completer.completeError(err, st);
        }
      } else if (rc == NvHostStatus.schemaMismatch.code) {
        final len = outLenPtr.value;
        final msg = len > 0
            ? utf8.decode(outPtr.asTypedList(len), allowMalformed: true)
            : 'invokeHostService failed: $rc';
        completer.completeError(DirectException(ModStatus.schemaMismatch.code, msg));
      } else {
        completer.completeError(DirectException(_mapHostStatus(rc), 'invokeHostService failed: $rc'));
      }
      return completer.future;
    } finally {
      if (!useScratchReq && request.isNotEmpty) NativeHeap.free(reqPtr);
      if (reentrant) {
        NativeHeap.free(outPtr);
        NativeHeap.free(outLenPtr);
        NativeHeap.free(outReqIdPtr);
      } else {
        _scratchInUse = false;
      }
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

  /// Cancels every in-flight request for [ownerTag] (synchronously draining cross-thread Rust
  /// completion callbacks), clears the event observer (synchronously draining cross-thread event
  /// callbacks), frees scratch buffers, and defers closing the `NativeCallable.listener` ports
  /// until the current event-loop turn finishes so any already-posted `NvOwnedBuf` messages are
  /// cleanly released instead of leaked.
  void dispose() {
    if (_closed) return;
    _closed = true;
    _onDispose?.call();
    if (_eventCallbackInstalled) {
      _eventCallbackInstalled = false;
      _api.setHostEventCallback(_handle, ffi.nullptr, ffi.nullptr);
    }
    if (ownerTag != 0) {
      _api.cancelHostRequest(_handle, ownerTag, 0);
    }
    for (final call in _pending.values) {
      call.detachCancel();
      call.onError(DirectException(ModStatus.cancelled.code, 'transport disposed'));
    }
    _pending.clear();
    _completeCallable.keepIsolateAlive = false;
    for (final list in _eventStreams.values) {
      for (final ctrl in list) {
        ctrl.close();
      }
    }
    _eventStreams.clear();
    _retained.clear();
    // Safe to free `_completeCtx` / `_eventCtx` immediately because `setHostEventCallback(null)`
    // and `cancelHostRequest(ownerTag, 0)` synchronously drained all Rust trampoline threads.
    NativeHeap.free(_reqScratch);
    NativeHeap.free(_outScratch);
    NativeHeap.free(_outLenScratch);
    NativeHeap.free(_outReqIdScratch);
    NativeHeap.free(_completeCtx);
    NativeHeap.free(_eventCtx);
    // Defer closing the listener callables by one event-loop turn so any messages already posted
    // to the Dart port before Rust drained are still delivered to `_onComplete`/`_onEvent` (which
    // see `_closed == true` and deterministically call `_api.releaseBuf(payload)`).
    // The turn is the isolate's own: a zone with simulated time (a widget test) might never take it.
    Zone.root.run(() {
      Timer.run(() {
        _completeCallable.close();
        _eventCallable.close();
      });
    });
  }
}
