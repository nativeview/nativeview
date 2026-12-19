part of 'hybrid.dart';

/// Dart signature matching [NvBytesSinkNative].
typedef NvBytesSinkDart = void Function(ffi.Pointer<ffi.Void> userCtx, ffi.Pointer<ffi.Uint8> ptr, int len);

/// Dart signature matching [NvAsyncBytesDoneNative].
typedef NvAsyncBytesDoneDart = void Function(
    ffi.Pointer<ffi.Void> userCtx, int requestId, int status, ffi.Pointer<ffi.Uint8> ptr, int len);

/// Dart signature matching [NvDirectRegisterOpsNative].
typedef NvDirectRegisterOpsDart = int Function(
  int interfaceId,
  int schemaHash,
  ffi.Pointer<ffi.Void> ops,
  int opsSize,
);

/// Dart signature matching [NvDirectUnregisterOpsNative].
typedef NvDirectUnregisterOpsDart = int Function(
  int interfaceId,
  int schemaHash,
  ffi.Pointer<ffi.Void> ops,
);

/// Dart signature matching [NvDirectEventSinkNative].
typedef NvDirectEventSinkDart = int Function(
  ffi.Pointer<ffi.Void> sinkCtx,
  NvSurfaceToken target,
  int serviceId,
  int eventId,
  int flags,
  ffi.Pointer<ffi.Uint8> ptr,
  int len,
);

/// Native/Dart signatures for `nativeview_abi`'s thread-safe zero-copy async ownership-transfer
/// bridge symbols exported by `export_<snake>_direct!` on async Rust modules.
typedef DirectAsyncCopyCreateNative = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.NativeFunction<NvHostInvokeCompleteNative>> listener,
  ffi.Pointer<ffi.Void> listenerCtx,
);
typedef DirectAsyncCopyCreateDart = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.NativeFunction<NvHostInvokeCompleteNative>> listener,
  ffi.Pointer<ffi.Void> listenerCtx,
);
typedef DirectAsyncCopyAfterStartNative = ffi.Uint8 Function(
  ffi.Pointer<ffi.Void> bridge,
  ffi.Uint8 startFailed,
);
typedef DirectAsyncCopyAfterStartDart = int Function(
  ffi.Pointer<ffi.Void> bridge,
  int startFailed,
);
typedef DirectAsyncReleaseBufNative = ffi.Void Function(NvOwnedBuf buf);
typedef DirectAsyncReleaseBufDart = void Function(NvOwnedBuf buf);

final NvSessionIdAllocator _syncSinkIds = NvSessionIdAllocator();
final Map<int, DirectBytesSink> _activeSyncSinks = <int, DirectBytesSink>{};

void _dispatchSyncBytesSink(
  ffi.Pointer<ffi.Void> userCtx,
  ffi.Pointer<ffi.Uint8> ptr,
  int len,
) {
  final sink = _activeSyncSinks[userCtx.address];
  sink?._onBytes(ptr, len);
}

final ffi.NativeCallable<NvBytesSinkNative> _sharedSyncBytesSinkCallable =
    ffi.NativeCallable<NvBytesSinkNative>.isolateLocal(_dispatchSyncBytesSink)
      ..keepIsolateAlive = false;

/// Synchronous `NvBytesSink` collector backed by a single hoisted isolate-local
/// `NativeCallable.isolateLocal` trampoline (zero per-call JIT allocation).
///
/// Pass both [nativeFunction] and [context] to C, and always release via [close] in a `finally`
/// block so the slot map entry is removed cleanly.
final class DirectBytesSink {
  DirectBytesSink([void Function(Uint8List view)? borrowVisitor])
      : _borrowVisitor = borrowVisitor,
        _id = _syncSinkIds.allocate(_activeSyncSinks.containsKey) {
    _activeSyncSinks[_id] = this;
  }

  final void Function(Uint8List view)? _borrowVisitor;
  final int _id;
  bool _called = false;
  bool _inFlight = false;
  bool _violated = false;
  bool _closed = false;
  Uint8List _bytes = Uint8List(0);

  /// Runs [invoke] with a borrowing [DirectBytesSink] whose native callback invokes [decode]
  /// straight over native memory (`ptr.asTypedList(len)`) with zero `Uint8List.fromList` copies.
  static T borrow<T>(
    int Function(DirectBytesSink sink) invoke,
    T Function(Uint8List view) decode, {
    void Function(int status)? checkStatus,
  }) {
    late T decoded;
    var hasDecoded = false;
    Object? decodeErr;
    StackTrace? decodeSt;
    final sink = DirectBytesSink((view) {
      try {
        decoded = decode(view);
        hasDecoded = true;
      } on Object catch (e, st) {
        decodeErr = e;
        decodeSt = st;
      }
    });
    try {
      final st = invoke(sink);
      if (sink.violated) {
        throw const DirectException(-11, 'peer violated NvBytesSink contract');
      }
      if (checkStatus != null) {
        checkStatus(st);
      } else if (st < 0) {
        throw DirectException(st, 'direct sync borrow failed: $st');
      }
      if (decodeErr != null) {
        Error.throwWithStackTrace(decodeErr!, decodeSt!);
      }
      if (!hasDecoded) {
        return decode(Uint8List(0));
      }
      return decoded;
    } finally {
      sink.close();
    }
  }

  ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>> get nativeFunction =>
      _sharedSyncBytesSinkCallable.nativeFunction;

  ffi.Pointer<ffi.Void> get context => ffi.Pointer<ffi.Void>.fromAddress(_id);

  bool get called => _called;
  bool get violated => _violated;
  Uint8List get bytes => _bytes;

  void _onBytes(ffi.Pointer<ffi.Uint8> ptr, int len) {
    if (_closed || _inFlight || _called) {
      _violated = true;
      return;
    }
    _inFlight = true;
    try {
      _called = true;
      if (len < 0 || len > 0xFFFFFFFF || (len > 0 && ptr == ffi.nullptr)) {
        _violated = true;
        return;
      }
      final visitor = _borrowVisitor;
      if (visitor != null) {
        visitor(len == 0 ? Uint8List(0) : ptr.asTypedList(len));
      } else {
        _bytes = len == 0 ? Uint8List(0) : Uint8List.fromList(ptr.asTypedList(len));
      }
    } finally {
      _inFlight = false;
    }
  }

  String takeString() {
    if (_bytes.isEmpty) {
      return '';
    }
    if (!isValidUtf8(_bytes)) {
      throw const DirectException(-11, 'peer returned invalid UTF-8');
    }
    return decodeUtf8PreserveBom(_bytes);
  }

  void close() {
    if (!_closed) {
      _closed = true;
      _activeSyncSinks.remove(_id);
    }
  }
}

final class _PendingDirectAsync {
  _PendingDirectAsync(this.requestId, this.deliver, this.releaseBuf);

  final int requestId;
  final void Function(int doneReqId, int status, NvOwnedBuf payload) deliver;
  final DirectAsyncReleaseBufDart releaseBuf;
}

final NvSessionIdAllocator _directAsyncCallIds = NvSessionIdAllocator();
final Map<int, _PendingDirectAsync> _activeDirectAsync = <int, _PendingDirectAsync>{};

void _dispatchDirectAsyncOwned(
  ffi.Pointer<ffi.Void> ctx,
  int doneReqId,
  int status,
  NvOwnedBuf payload,
) {
  final entry = _activeDirectAsync.remove(ctx.address);
  if (_activeDirectAsync.isEmpty) {
    _sharedDirectAsyncCallable.keepIsolateAlive = false;
  }
  if (entry == null) {
    if (payload.release != ffi.nullptr) {
      final rel = payload.release.asFunction<void Function(ffi.Pointer<ffi.Void>)>();
      rel(payload.releaseCtx);
    }
    return;
  }
  entry.deliver(doneReqId, status, payload);
}

/// Single hoisted isolate-wide listener shared by all [DirectAsyncBridge] calls (0 per-call
/// `NativeCallable.listener` allocations and 0 Dart-side payload copies).
final ffi.NativeCallable<NvHostInvokeCompleteNative> _sharedDirectAsyncCallable =
    ffi.NativeCallable<NvHostInvokeCompleteNative>.listener(_dispatchDirectAsyncOwned)
      ..keepIsolateAlive = false;

/// Thread-safe asynchronous direct-FFI completion bridge backed by `nativeview_abi::direct_async_copy_*`
/// and ONE hoisted `NativeCallable<NvHostInvokeCompleteNative>.listener` transferring owned
/// `NvOwnedBuf` external typed data with a `NativeFinalizerFunction` (zero Dart copies).
final class DirectAsyncBridge {
  DirectAsyncBridge({
    required this.create,
    required this.trampoline,
    required this.afterStart,
    required this.releaseBuf,
  });

  factory DirectAsyncBridge.resolve(ffi.DynamicLibrary library, String cPrefix) {
    return DirectAsyncBridge(
      create: library.lookupFunction<DirectAsyncCopyCreateNative, DirectAsyncCopyCreateDart>(
        '${cPrefix}_async_copy_create',
      ),
      trampoline: library.lookup<ffi.NativeFunction<NvAsyncBytesDoneNative>>(
        '${cPrefix}_async_copy_trampoline',
      ),
      afterStart: library.lookupFunction<DirectAsyncCopyAfterStartNative, DirectAsyncCopyAfterStartDart>(
        '${cPrefix}_async_copy_after_start',
      ),
      releaseBuf: library.lookupFunction<DirectAsyncReleaseBufNative, DirectAsyncReleaseBufDart>(
        '${cPrefix}_async_release_buf',
      ),
    );
  }

  final DirectAsyncCopyCreateDart create;
  final ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>> trampoline;
  final DirectAsyncCopyAfterStartDart afterStart;
  final DirectAsyncReleaseBufDart releaseBuf;

  Future<T> call<T>(
    int requestId,
    int Function(
      ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>> onDone,
      ffi.Pointer<ffi.Void> doneCtx,
    ) start,
    T Function(int status, Uint8List bytes) decode, {
    NvCancelToken? cancelToken,
    void Function(int requestId)? onCancel,
  }) {
    if (cancelToken?.isCancelled ?? false) {
      return Future<T>.error(DirectException(ModStatus.cancelled.code, 'cancelled'));
    }
    final completer = Completer<T>();
    final callId = _directAsyncCallIds.allocate(_activeDirectAsync.containsKey);
    var started = false;
    var cancelPending = false;
    void Function()? detachCancel;
    _activeDirectAsync[callId] = _PendingDirectAsync(
      requestId,
      (doneReqId, status, payload) {
        detachCancel?.call();
        detachCancel = null;
        Uint8List bytes;
        if (payload.len <= 0 || payload.ptr == ffi.nullptr) {
          if (payload.release != ffi.nullptr) {
            releaseBuf(payload);
          }
          bytes = Uint8List(0);
        } else if (payload.release != ffi.nullptr) {
          // Zero-copy external typed data backed directly by Rust's NvSharedBytes allocation.
          bytes = payload.ptr.asTypedList(
            payload.len,
            finalizer: payload.release.cast<ffi.NativeFinalizerFunction>(),
            token: payload.releaseCtx,
          );
        } else {
          bytes = Uint8List.fromList(checkedNativeBytes(payload.ptr, payload.len));
        }
        try {
          if (completer.isCompleted) {
            return;
          }
          if (doneReqId != requestId) {
            completer.completeError(const DirectException(-11, 'async request_id mismatch'));
            return;
          }
          completer.complete(decode(status, bytes));
        } on Object catch (err, st) {
          if (!completer.isCompleted) {
            completer.completeError(err, st);
          }
        }
      },
      releaseBuf,
    );
    _sharedDirectAsyncCallable.keepIsolateAlive = true;

    if (cancelToken != null && onCancel != null) {
      detachCancel = cancelToken.onCancel(() {
        if (started) {
          if (!completer.isCompleted) onCancel(requestId);
        } else {
          cancelPending = true;
        }
      });
    }

    final bridge = create(
      _sharedDirectAsyncCallable.nativeFunction,
      ffi.Pointer<ffi.Void>.fromAddress(callId),
    );
    if (bridge == ffi.nullptr) {
      detachCancel?.call();
      detachCancel = null;
      _activeDirectAsync.remove(callId);
      if (_activeDirectAsync.isEmpty) _sharedDirectAsyncCallable.keepIsolateAlive = false;
      return Future<T>.error(const DirectException(-8, 'failed to allocate direct async bridge'));
    }

    final int rc;
    try {
      rc = start(trampoline, bridge);
    } on Object {
      detachCancel?.call();
      detachCancel = null;
      final alreadyFired = afterStart(bridge, 1);
      if (alreadyFired == 0) {
        _activeDirectAsync.remove(callId);
        if (_activeDirectAsync.isEmpty) _sharedDirectAsyncCallable.keepIsolateAlive = false;
      }
      rethrow;
    }

    final alreadyFired = afterStart(bridge, rc != 0 ? 1 : 0);
    if (rc != 0 && alreadyFired == 0) {
      detachCancel?.call();
      detachCancel = null;
      _activeDirectAsync.remove(callId);
      if (_activeDirectAsync.isEmpty) _sharedDirectAsyncCallable.keepIsolateAlive = false;
      completer.completeError(
        DirectException(rc < 0 ? rc : ModStatus.codec.code, 'direct async start error ($rc)'),
      );
      return completer.future;
    }
    started = true;
    if (cancelPending && !completer.isCompleted && rc == 0) {
      onCancel?.call(requestId);
    }
    return completer.future;
  }
}

/// Validates a borrowed native `(ptr, len)` byte slice for Dart `impl = "host"` thunks.
/// Returns `null` when `(ptr, len)` is invalid (negative/overflowing length or null with `len > 0`).
Uint8List? directTryReadBorrowedBytes(ffi.Pointer<ffi.Uint8> ptr, int len) {
  if (len < 0 || len > 0xFFFFFFFF || (len > 0 && ptr == ffi.nullptr)) {
    return null;
  }
  return len == 0 ? Uint8List(0) : Uint8List.fromList(ptr.asTypedList(len));
}

/// Validates and decodes a borrowed native `(ptr, len)` UTF-8 slice for Dart `impl = "host"` thunks
/// directly from native memory with zero intermediate `Uint8List` copy.
/// Returns `null` when the slice or UTF-8 bytes are invalid.
String? directTryReadBorrowedUtf8(ffi.Pointer<ffi.Uint8> ptr, int len) {
  if (len < 0 || len > 0xFFFFFFFF || (len > 0 && ptr == ffi.nullptr)) {
    return null;
  }
  if (len == 0) {
    return '';
  }
  final view = ptr.asTypedList(len);
  if (!isValidUtf8(view)) {
    return null;
  }
  return decodeUtf8PreserveBom(view);
}

/// Builds a canonical [NvSurfaceToken] (`surfaceId == 0 => reloadGen = 0`, matching Rust
/// `SurfaceToken::canonicalize()`). Pass `(0, 0)` to broadcast to all active surfaces.
NvSurfaceToken nvSurfaceToken({int surfaceId = 0, int reloadGen = 0}) =>
    ffi.Struct.create<NvSurfaceToken>()
      ..surfaceId = surfaceId
      ..reloadGen = surfaceId == 0 ? 0 : reloadGen;

/// Emits an encoded direct-FFI event payload through [sink] with zero allocation on empty payloads.
int directEmitEventBytes(
  NvDirectEventSink sink,
  NvSurfaceToken target,
  int serviceId,
  int eventId,
  bool retained,
  Uint8List payload,
) {
  if (sink.emitFn == ffi.nullptr) {
    return ModStatus.unsupported.code;
  }
  final emitFn = sink.emitFn.asFunction<NvDirectEventSinkDart>();
  final flags = retained ? nvDirectEventFlagRetained : 0;
  final canonicalTarget = target.surfaceId == 0
      ? nvSurfaceToken()
      : nvSurfaceToken(surfaceId: target.surfaceId, reloadGen: target.reloadGen);
  if (payload.isEmpty) {
    return emitFn(sink.sinkCtx, canonicalTarget, serviceId, eventId, flags, ffi.nullptr, 0);
  }
  return withNativeScratchSlice<int>(
    payload,
    (ptr, len) => emitFn(sink.sinkCtx, canonicalTarget, serviceId, eventId, flags, ptr, len),
  );
}
