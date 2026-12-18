/// `dart:ffi` [NvServiceTransport] routing calls through `NvRuntimeApi.invokeHostService`,
/// `cancelHostRequest`, and `setHostEventCallback`.
library;

import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../ffi/native_heap.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import 'api.dart';
import 'direct_hybrid.dart';
import 'hybrid.dart';
import 'service_transport.dart';

int _nextDartOwnerTag = 1;

int _allocDartOwnerTag() {
  final tag = _nextDartOwnerTag;
  _nextDartOwnerTag = tag >= 0x7FFFFFFF ? 1 : tag + 1;
  return tag;
}

/// Native [NvServiceTransport] backed by a live [RuntimeApi] + `NvRuntimeHandle`.
///
/// Owner-thread affinity matches [RuntimeSession]: uses `NativeCallable.isolateLocal` so borrowed
/// `NvBufferSlice` payloads are copied synchronously into owned `Uint8List` buffers before Rust
/// reclaims its stack/temporary slice (zero UAF).
final class NvRuntimeRouterTransport implements NvServiceTransport {
  NvRuntimeRouterTransport(this._api, this._handle, {int? ownerTag})
      : ownerTag = ownerTag ?? _allocDartOwnerTag() {
    _completeCallable = ffi.NativeCallable<NvHostInvokeCompleteNative>.isolateLocal(_onComplete);
    _eventCallable = ffi.NativeCallable<NvHostEventCallbackNative>.isolateLocal(_onEvent);
  }

  final RuntimeApi _api;
  final ffi.Pointer<ffi.Void> _handle;
  final int ownerTag;

  late final ffi.NativeCallable<NvHostInvokeCompleteNative> _completeCallable;
  late final ffi.NativeCallable<NvHostEventCallbackNative> _eventCallable;
  final Map<int, Completer<Uint8List>> _pending = <int, Completer<Uint8List>>{};
  final Map<int, List<StreamController<NvRawHostEvent>>> _eventStreams =
      <int, List<StreamController<NvRawHostEvent>>>{};
  final Map<int, Map<int, NvRawHostEvent>> _retained = <int, Map<int, NvRawHostEvent>>{};
  int _nextCtxId = 1;
  bool _eventCallbackInstalled = false;
  bool _closed = false;

  void _onComplete(ffi.Pointer<ffi.Void> ctx, int reqId, int status, NvBufferSlice payload) {
    final completer = _pending.remove(ctx.address);
    if (completer == null || completer.isCompleted) return;
    if (status == HostStatus.ok.code) {
      if (payload.len > 0 && payload.ptr != ffi.nullptr) {
        completer.complete(Uint8List.fromList(payload.ptr.asTypedList(payload.len)));
      } else {
        completer.complete(Uint8List(0));
      }
    } else {
      completer.completeError(
        DirectException(status < 0 ? status : ModStatus.internalError.code, 'host async call failed'),
      );
    }
  }

  void _onEvent(ffi.Pointer<ffi.Void> ctx, int serviceId, int eventId, int flags, NvBufferSlice payload) {
    final bytes = (payload.len > 0 && payload.ptr != ffi.nullptr)
        ? Uint8List.fromList(payload.ptr.asTypedList(payload.len))
        : Uint8List(0);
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

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (_closed) {
      throw DirectException(ModStatus.cancelled.code, 'transport closed');
    }
    final reqPtr = request.isEmpty ? ffi.nullptr.cast<ffi.Uint8>() : NativeHeap.zeroed<ffi.Uint8>(request.length);
    const outCap = 256;
    final outBuf = NativeHeap.zeroed<ffi.Uint8>(outCap);
    final outLen = NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>());
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        outBuf, outCap, outLen, ffi.nullptr, ffi.nullptr, ffi.nullptr,
      );
      if (rc == HostStatus.ok.code) {
        final len = outLen.value;
        return len == 0 ? Uint8List(0) : Uint8List.fromList(outBuf.asTypedList(len));
      }
      if (rc == HostStatus.bufferTooSmall.code) {
        final need = outLen.value;
        final bigBuf = NativeHeap.zeroed<ffi.Uint8>(need);
        try {
          final rc2 = _api.invokeHostService(
            _handle, ownerTag, serviceId, methodId, reqSlice,
            bigBuf, need, outLen, ffi.nullptr, ffi.nullptr, ffi.nullptr,
          );
          if (rc2 == HostStatus.ok.code) {
            final len = outLen.value;
            return len == 0 ? Uint8List(0) : Uint8List.fromList(bigBuf.asTypedList(len));
          }
          throw DirectException(
            rc2 < 0 ? rc2 : ModStatus.internalError.code,
            'invokeHostService retry failed: $rc2',
          );
        } finally {
          NativeHeap.free(bigBuf);
        }
      }
      throw DirectException(
        rc < 0 ? rc : ModStatus.internalError.code,
        'invokeHostService failed: $rc',
      );
    } finally {
      if (request.isNotEmpty) NativeHeap.free(reqPtr);
      NativeHeap.free(outBuf);
      NativeHeap.free(outLen);
    }
  }

  @override
  Future<Uint8List> invokeAsync(int serviceId, int methodId, Uint8List request) {
    if (_closed) {
      return Future<Uint8List>.error(DirectException(ModStatus.cancelled.code, 'transport closed'));
    }
    final completer = Completer<Uint8List>();
    final ctxId = _nextCtxId++;
    _pending[ctxId] = completer;

    final reqPtr = request.isEmpty ? ffi.nullptr.cast<ffi.Uint8>() : NativeHeap.zeroed<ffi.Uint8>(request.length);
    const outCap = 256;
    final outBuf = NativeHeap.zeroed<ffi.Uint8>(outCap);
    final outLen = NativeHeap.zeroed<ffi.Size>(ffi.sizeOf<ffi.Size>());
    final outReqId = NativeHeap.zeroed<ffi.Uint64>(ffi.sizeOf<ffi.Uint64>());
    try {
      if (request.isNotEmpty) {
        reqPtr.asTypedList(request.length).setAll(0, request);
      }
      final reqSlice = ffi.Struct.create<NvBufferSlice>()
        ..ptr = reqPtr
        ..len = request.length;
      final rc = _api.invokeHostService(
        _handle, ownerTag, serviceId, methodId, reqSlice,
        outBuf, outCap, outLen, outReqId, _completeCallable.nativeFunction,
        ffi.Pointer<ffi.Void>.fromAddress(ctxId),
      );
      if (rc == HostStatus.pending.code) {
        return completer.future;
      }
      final removed = _pending.remove(ctxId);
      if (removed == null || removed.isCompleted) {
        return completer.future;
      }
      if (rc == HostStatus.ok.code) {
        final len = outLen.value;
        removed.complete(len == 0 ? Uint8List(0) : Uint8List.fromList(outBuf.asTypedList(len)));
      } else if (rc == HostStatus.bufferTooSmall.code) {
        final need = outLen.value;
        final bigBuf = NativeHeap.zeroed<ffi.Uint8>(need);
        try {
          final rc2 = _api.invokeHostService(
            _handle, ownerTag, serviceId, methodId, reqSlice,
            bigBuf, need, outLen, ffi.nullptr, ffi.nullptr, ffi.nullptr,
          );
          if (rc2 == HostStatus.ok.code) {
            final len = outLen.value;
            removed.complete(len == 0 ? Uint8List(0) : Uint8List.fromList(bigBuf.asTypedList(len)));
          } else {
            removed.completeError(DirectException(
              rc2 < 0 ? rc2 : ModStatus.internalError.code,
              'invokeHostService retry failed: $rc2',
            ));
          }
        } finally {
          NativeHeap.free(bigBuf);
        }
      } else {
        removed.completeError(DirectException(
          rc < 0 ? rc : ModStatus.internalError.code,
          'invokeHostService failed: $rc',
        ));
      }
      return completer.future;
    } finally {
      if (request.isNotEmpty) NativeHeap.free(reqPtr);
      NativeHeap.free(outBuf);
      NativeHeap.free(outLen);
      NativeHeap.free(outReqId);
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
          _api.setHostEventCallback(_handle, _eventCallable.nativeFunction, ffi.nullptr);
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

  /// Cancels every in-flight request for [ownerTag], clears the event observer, and closes native callables.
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
    for (final c in _pending.values) {
      if (!c.isCompleted) {
        c.completeError(DirectException(ModStatus.cancelled.code, 'transport disposed'));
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
    _completeCallable.close();
    _eventCallable.close();
  }
}
