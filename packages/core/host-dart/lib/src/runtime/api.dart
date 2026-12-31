/// Validated `dart:ffi` binding of the single `NvRuntimeApi` vtable exported by `libnv_runtime`
/// (`nv_runtime_get_interface`), plus the error type shared by sessions.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:io' show Platform;
import 'dart:typed_data' show Float32List, Uint8List;

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import '../codec/key64.dart';
import '../ffi/native_heap.dart';
import '../scene/box_shape.dart';

typedef NvBoxShapeResolveNative = ffi.Uint8 Function(
  ffi.Pointer<ffi.Uint8> shapeBytes,
  ffi.Uint32 shapeLen,
  ffi.Float x,
  ffi.Float y,
  ffi.Float width,
  ffi.Float height,
  ffi.Float insetPx,
  ffi.Pointer<ffi.Uint8> outVerbs,
  ffi.Uint32 verbCap,
  ffi.Pointer<ffi.Float> outCoords,
  ffi.Uint32 coordCap,
  ffi.Pointer<ffi.Uint32> outVerbCount,
  ffi.Pointer<ffi.Uint32> outCoordCount,
);

typedef NvBoxShapeResolveDart = int Function(
  ffi.Pointer<ffi.Uint8> shapeBytes,
  int shapeLen,
  double x,
  double y,
  double width,
  double height,
  double insetPx,
  ffi.Pointer<ffi.Uint8> outVerbs,
  int verbCap,
  ffi.Pointer<ffi.Float> outCoords,
  int coordCap,
  ffi.Pointer<ffi.Uint32> outVerbCount,
  ffi.Pointer<ffi.Uint32> outCoordCount,
);

typedef NvBoxShapeContainsPointNative = ffi.Uint8 Function(
  ffi.Pointer<ffi.Uint8> shapeBytes,
  ffi.Uint32 shapeLen,
  ffi.Float px,
  ffi.Float py,
  ffi.Float width,
  ffi.Float height,
);

typedef NvBoxShapeContainsPointDart = int Function(
  ffi.Pointer<ffi.Uint8> shapeBytes,
  int shapeLen,
  double px,
  double py,
  double width,
  double height,
);

typedef NvReleaseBufNative = ffi.Void Function(NvOwnedBuf buf);
typedef NvReleaseBufDart = void Function(NvOwnedBuf buf);

/// Trampoline context matching Rust `NvOwnedCompleteCtx` / `NvOwnedEventCtx`.
final class NvOwnedCallbackCtx extends ffi.Struct {
  external ffi.Pointer<ffi.Void> innerCb;
  external ffi.Pointer<ffi.Void> innerCtx;
}

/// Status-carrying failure of one `NvRuntimeApi` call (`message` includes `last_error`).
final class RuntimeException implements Exception {
  const RuntimeException(this.status, this.message);

  final NvRuntimeStatus status;
  final String message;

  @override
  String toString() => 'RuntimeException(${status.name}): $message';
}

/// Splits a VM `int` holding raw `u64` bits into exact `Key64` halves.
Key64 key64FromBits(int bits) => Key64(bits & 0xFFFFFFFF, (bits >>> 32) & 0xFFFFFFFF);

/// One loaded, version- and schema-checked `NvRuntimeApi` with every slot bound once.
final class RuntimeApi {
  RuntimeApi._(this.library, this.vtable)
      : create = vtable.ref.create.asFunction(),
        destroy = vtable.ref.destroy.asFunction(),
        setWakeCallback = vtable.ref.setWakeCallback.asFunction(),
        setViewport = vtable.ref.setViewport.asFunction(),
        setParagraphMeasurer = vtable.ref.setParagraphMeasurer.asFunction(),
        attachAppInterface = vtable.ref.attachAppInterface.asFunction(),
        loadAppModule = vtable.ref.loadAppModule.asFunction(),
        setProps = vtable.ref.setProps.asFunction(),
        drainEmittedEvents = vtable.ref.drainEmittedEvents.asFunction(),
        snapshotState = vtable.ref.snapshotState.asFunction(),
        restoreState = vtable.ref.restoreState.asFunction(),
        saveStateFile = vtable.ref.saveStateFile.asFunction(),
        restoreStateFile = vtable.ref.restoreStateFile.asFunction(),
        clearStateFile = vtable.ref.clearStateFile.asFunction(),
        applyHotPatch = vtable.ref.applyHotPatch.asFunction(),
        resourcePayload = vtable.ref.resourcePayload.asFunction(),
        submitNv02 = vtable.ref.submitNv02.asFunction(),
        tick = vtable.ref.tick.asFunction(),
        tickEx = vtable.ref.tickEx.asFunction(),
        dispatchEvents = vtable.ref.dispatchEvents.asFunction(),
        dispatchEventsEx = vtable.ref.dispatchEventsEx.asFunction(),
        hitTest = vtable.ref.hitTest.asFunction(),
        hitTestPainted = vtable.ref.hitTestPainted.asFunction(),
        focusTraverse = vtable.ref.focusTraverse.asFunction(),
        scrollBy = vtable.ref.scrollBy.asFunction(),
        scrollTo = vtable.ref.scrollTo.asFunction(),
        sceneAcquire = vtable.ref.sceneAcquire.asFunction(),
        sceneRelease = vtable.ref.sceneRelease.asFunction(),
        getMetrics = vtable.ref.getMetrics.asFunction(),
        pairConnect = vtable.ref.pairConnect.asFunction(),
        pairDisconnect = vtable.ref.pairDisconnect.asFunction(),
        pairIsConnected = vtable.ref.pairIsConnected.asFunction(),
        _lastError = vtable.ref.lastError.asFunction(),
        measureSurface = vtable.ref.measureSurface.asFunction(),
        setIntrinsicSizeInvalidatedCallback = vtable.ref.setIntrinsicSizeInvalidatedCallback.asFunction(),
        saveFrame0File = vtable.ref.saveFrame0File.asFunction(),
        bootFrame0File = vtable.ref.bootFrame0File.asFunction(),
        bootFrame0Bytes = vtable.ref.bootFrame0Bytes.asFunction(),
        setHostCallbacks = vtable.ref.setHostCallbacks.asFunction(),
        completeHostRequest = vtable.ref.completeHostRequest.asFunction(),
        pushHostEvent = vtable.ref.pushHostEvent.asFunction(),
        publishHostChannel = vtable.ref.publishHostChannel.asFunction(),
        registerHostOps = vtable.ref.registerHostOps.asFunction(),
        unregisterHostOps = vtable.ref.unregisterHostOps.asFunction(),
        getHostOps = vtable.ref.getHostOps.asFunction(),
        directAsyncDone = vtable.ref.directAsyncDone.asFunction(),
        directEventEmit = vtable.ref.directEventEmit.asFunction(),
        directSurfaceToken = vtable.ref.directSurfaceToken.asFunction(),
        notifyMemoryPressure = vtable.ref.notifyMemoryPressure.asFunction(),
        setGestureSettings = vtable.ref.setGestureSettings.asFunction(),
        setReducedMotion = vtable.ref.setReducedMotion.asFunction(),
        addTickHook = vtable.ref.addTickHook.asFunction(),
        removeTickHook = vtable.ref.removeTickHook.asFunction(),
        setLeafMeasurer = vtable.ref.setLeafMeasurer.asFunction(),
        invokeHostService = vtable.ref.invokeHostService.asFunction(),
        cancelHostRequest = vtable.ref.cancelHostRequest.asFunction(),
        setHostEventCallback = vtable.ref.setHostEventCallback.asFunction(),
        ownedCompleteTrampoline = library.lookup<ffi.NativeFunction<NvHostInvokeCompleteNative>>(
          'nv_runtime_owned_complete_trampoline',
        ),
        ownedEventTrampoline = library.lookup<ffi.NativeFunction<NvHostEventCallbackNative>>(
          'nv_runtime_owned_event_trampoline',
        ),
        releaseBuf = library.lookupFunction<NvReleaseBufNative, NvReleaseBufDart>(
          'nv_runtime_release_buf',
        ),
        boxShapeResolve = library.lookupFunction<NvBoxShapeResolveNative, NvBoxShapeResolveDart>(
          'nv_box_shape_resolve',
        ),
        boxShapeContainsPoint = library.lookupFunction<NvBoxShapeContainsPointNative, NvBoxShapeContainsPointDart>(
          'nv_box_shape_contains_point',
        );

  /// Resolves `nv_runtime_get_interface` from [library] and validates the returned vtable.
  ///
  /// Throws [ArgumentError] when the symbol is missing and [StateError] when the library speaks a
  /// different ABI version, vtable size, or schema hash, or leaves any slot NULL.
  factory RuntimeApi.fromLibrary(ffi.DynamicLibrary library) {
    final getInterface = library.lookupFunction<NvRuntimeGetInterfaceNative, NvRuntimeGetInterfaceDart>(
      'nv_runtime_get_interface',
    );
    final vtable = getInterface(nvRuntimeAbiVersion);
    if (vtable.address == 0) {
      throw StateError('nv_runtime_get_interface($nvRuntimeAbiVersion) returned NULL (ABI version mismatch)');
    }
    final api = vtable.ref;
    if (api.abiVersion != nvRuntimeAbiVersion) {
      throw StateError('runtime ABI version ${api.abiVersion} != $nvRuntimeAbiVersion');
    }
    if (api.structSize != ffi.sizeOf<NvRuntimeApi>()) {
      throw StateError('runtime vtable is ${api.structSize} bytes, binding expects ${ffi.sizeOf<NvRuntimeApi>()}');
    }
    final schema = key64FromBits(api.schemaHash);
    if (schema != nvRuntimeSchemaHash) {
      throw StateError('runtime schema $schema != $nvRuntimeSchemaHash (regenerate bindings)');
    }
    if (!runtimeApiSlotsComplete(vtable)) {
      throw StateError('runtime vtable leaves a slot NULL (of $nvRuntimeApiSlotCount)');
    }
    return RuntimeApi._(library, vtable);
  }

  /// Opens `libnv_runtime` at [path]; without one, the platform library name on the loader path,
  /// or the process image on iOS (where `libnv_runtime` is always statically linked).
  factory RuntimeApi.open([String? path]) => path == null && Platform.isIOS
      ? RuntimeApi.process()
      : RuntimeApi.fromLibrary(ffi.DynamicLibrary.open(path ?? defaultLibraryName));

  /// Uses a `libnv_runtime` statically linked into the running process (iOS, CMake hosts).
  factory RuntimeApi.process() => RuntimeApi.fromLibrary(ffi.DynamicLibrary.process());

  /// `libnv_runtime.dylib` / `libnv_runtime.so` / `nv_runtime.dll`.
  static String get defaultLibraryName => Platform.isWindows
      ? 'nv_runtime.dll'
      : Platform.isMacOS || Platform.isIOS
          ? 'libnv_runtime.dylib'
          : 'libnv_runtime.so';

  final ffi.DynamicLibrary library;
  final ffi.Pointer<NvRuntimeApi> vtable;

  final NvRuntimeCreateDart create;
  final NvRuntimeDestroyDart destroy;
  final NvRuntimeSetWakeCallbackDart setWakeCallback;
  final NvRuntimeSetViewportDart setViewport;
  final NvRuntimeSetParagraphMeasurerDart setParagraphMeasurer;
  final NvRuntimeAttachAppInterfaceDart attachAppInterface;
  final NvRuntimeLoadAppModuleDart loadAppModule;
  final NvRuntimeSetPropsDart setProps;
  final NvRuntimeDrainEmittedEventsDart drainEmittedEvents;
  final NvRuntimeSnapshotStateDart snapshotState;
  final NvRuntimeRestoreStateDart restoreState;
  final NvRuntimeSaveStateFileDart saveStateFile;
  final NvRuntimeRestoreStateFileDart restoreStateFile;
  final NvRuntimeClearStateFileDart clearStateFile;
  final NvRuntimeApplyHotPatchDart applyHotPatch;
  final NvRuntimeResourcePayloadDart resourcePayload;
  final NvRuntimeSubmitNv02Dart submitNv02;
  final NvRuntimeTickDart tick;
  final NvRuntimeTickExDart tickEx;
  final NvRuntimeDispatchEventsDart dispatchEvents;
  final NvRuntimeDispatchEventsExDart dispatchEventsEx;
  final NvRuntimeHitTestDart hitTest;
  final NvRuntimeHitTestPaintedDart hitTestPainted;
  final NvRuntimeFocusTraverseDart focusTraverse;
  final NvRuntimeScrollByDart scrollBy;
  final NvRuntimeScrollToDart scrollTo;
  final NvRuntimeSceneAcquireDart sceneAcquire;
  final NvRuntimeSceneReleaseDart sceneRelease;
  final NvRuntimeGetMetricsDart getMetrics;
  final NvRuntimePairConnectDart pairConnect;
  final NvRuntimePairDisconnectDart pairDisconnect;
  final NvRuntimePairIsConnectedDart pairIsConnected;
  final NvRuntimeLastErrorDart _lastError;
  final NvRuntimeMeasureSurfaceDart measureSurface;
  final NvRuntimeSetIntrinsicSizeInvalidatedCallbackDart setIntrinsicSizeInvalidatedCallback;
  final NvRuntimeSaveFrame0FileDart saveFrame0File;
  final NvRuntimeBootFrame0FileDart bootFrame0File;
  final NvRuntimeBootFrame0BytesDart bootFrame0Bytes;
  final NvRuntimeSetHostCallbacksDart setHostCallbacks;
  final NvRuntimeCompleteHostRequestDart completeHostRequest;
  final NvRuntimePushHostEventDart pushHostEvent;
  final NvRuntimePublishHostChannelDart publishHostChannel;
  final NvRuntimeRegisterHostOpsDart registerHostOps;
  final NvRuntimeUnregisterHostOpsDart unregisterHostOps;
  final NvRuntimeGetHostOpsDart getHostOps;
  final NvRuntimeDirectAsyncDoneDart directAsyncDone;
  final NvRuntimeDirectEventEmitDart directEventEmit;
  final NvRuntimeDirectSurfaceTokenDart directSurfaceToken;
  final NvRuntimeNotifyMemoryPressureDart notifyMemoryPressure;
  final NvRuntimeSetGestureSettingsDart setGestureSettings;
  final NvRuntimeSetReducedMotionDart setReducedMotion;
  final NvRuntimeAddTickHookDart addTickHook;
  final NvRuntimeRemoveTickHookDart removeTickHook;
  final NvRuntimeSetLeafMeasurerDart setLeafMeasurer;
  final NvRuntimeInvokeHostServiceDart invokeHostService;
  final NvRuntimeCancelHostRequestDart cancelHostRequest;
  final NvRuntimeSetHostEventCallbackDart setHostEventCallback;
  final ffi.Pointer<ffi.NativeFunction<NvHostInvokeCompleteNative>> ownedCompleteTrampoline;
  final ffi.Pointer<ffi.NativeFunction<NvHostEventCallbackNative>> ownedEventTrampoline;
  final NvReleaseBufDart releaseBuf;
  final NvBoxShapeResolveDart boxShapeResolve;
  final NvBoxShapeContainsPointDart boxShapeContainsPoint;

  /// Non-reloaded `DirectEventHub` push-event sink backed by `vtable.ref.directEventEmit`.
  NvDirectEventSink get directEventSink => ffi.Struct.create<NvDirectEventSink>()
    ..sinkCtx = ffi.nullptr
    ..emitFn = vtable.ref.directEventEmit.cast<ffi.NativeFunction<NvDirectEventSinkNative>>();

  /// Raw C function pointer of `vtable.ref.directAsyncDone` for direct-FFI async completions.
  ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>> get directAsyncDonePtr =>
      vtable.ref.directAsyncDone.cast<ffi.NativeFunction<NvAsyncBytesDoneNative>>();

  /// Thread-local diagnostic text of the last failing call on this thread (`''` when none).
  String lastError() {
    final needed = _lastError(ffi.nullptr, 0);
    if (needed == 0) {
      return '';
    }
    // Returns the full byte length; copies at most `cap - 1` bytes plus a NUL.
    final buf = NativeHeap.zeroed<ffi.Uint8>(needed + 1);
    try {
      final total = _lastError(buf, needed + 1);
      return utf8.decode(buf.asTypedList(total < needed ? total : needed), allowMalformed: true);
    } finally {
      NativeHeap.free(buf);
    }
  }

  /// Throws [RuntimeException] unless [status] is `NV_RUNTIME_OK`.
  void check(int status, String what) {
    if (status != NvRuntimeStatus.ok.code) {
      throw RuntimeException(NvRuntimeStatus.fromCode(status) ?? NvRuntimeStatus.error, '$what: ${lastError()}');
    }
  }
}

/// Resolves a module's `nv_get_interface` (or [symbol]) for `RuntimeSession.attachApp`.
ffi.Pointer<ffi.NativeFunction<NvGetInterfaceNative>> lookupAppInterface(
  ffi.DynamicLibrary module, {
  String symbol = 'nv_get_interface',
}) =>
    module.lookup<ffi.NativeFunction<NvGetInterfaceNative>>(symbol);

/// Reusable native-scratch resolver over `nv_box_shape_resolve` / `nv_box_shape_contains_point`.
///
/// Allocates its native input/output scratch buffers once (growing on demand for complex paths),
/// performs zero allocations on steady frames, and frees all native memory in [dispose].
final class BoxShapeFfiResolver implements NvBoxShapeResolver {
  static final List<BoxShapeFfiResolver> _liveResolvers = <BoxShapeFfiResolver>[];

  BoxShapeFfiResolver(this._api) : _registered = true {
    _liveResolvers.add(this);
    if (nvDefaultBoxShapeResolver == null) {
      nvSetDefaultBoxShapeResolver(this);
    }
  }

  BoxShapeFfiResolver._ephemeral(this._api) : _registered = false;

  final bool _registered;

  static const int _initialShapeBytes = 256;
  static const int _initialVerbs = 128;
  static const int _initialCoords = 512;
  static const int _maxShapeBytes = 65536 * 4;

  /// Upper bound on resolved verbs; larger truncation requests are rejected, never allocated.
  static const int maxOutVerbs = 1 << 20;

  /// Upper bound on resolved coordinates (mirrors `kMaxOutCoords` in `host-java/jni/BoxShape.cpp`).
  static const int maxOutCoords = 1 << 22;

  /// Doubles [current] up to [cap], at least [need].
  static int _grown(int current, int need, int cap) {
    final doubled = current * 2;
    final next = need > doubled ? need : doubled;
    return next > cap ? cap : next;
  }

  final RuntimeApi _api;

  ffi.Pointer<ffi.Uint8> _shapeBuf = NativeHeap.zeroed<ffi.Uint8>(_initialShapeBytes);
  int _shapeCap = _initialShapeBytes;
  late Uint8List _shapeView = _shapeBuf.asTypedList(_shapeCap);

  ffi.Pointer<ffi.Uint8> _verbs = NativeHeap.zeroed<ffi.Uint8>(_initialVerbs);
  int _verbCap = _initialVerbs;
  late Uint8List _verbView = _verbs.asTypedList(_verbCap);

  ffi.Pointer<ffi.Float> _coords = NativeHeap.zeroed<ffi.Float>(_initialCoords * 4);
  int _coordCap = _initialCoords;
  late Float32List _coordView = _coords.asTypedList(_coordCap);

  ffi.Pointer<ffi.Uint32> _counts = NativeHeap.zeroed<ffi.Uint32>(8);
  bool _disposed = false;
  bool _inUse = false;

  bool get isDisposed => _disposed;

  bool _stageShape(Uint8List bytes) {
    if (_disposed || !nvBoxShapeBytesActive(bytes) || bytes.length > _maxShapeBytes) {
      return false;
    }
    if (bytes.length > _shapeCap) {
      final nextCap = bytes.length > _shapeCap * 2 ? bytes.length : _shapeCap * 2;
      final next = NativeHeap.zeroed<ffi.Uint8>(nextCap);
      NativeHeap.free(_shapeBuf);
      _shapeBuf = next;
      _shapeCap = nextCap;
      _shapeView = _shapeBuf.asTypedList(_shapeCap);
    }
    _shapeView.setRange(0, bytes.length, bytes);
    return true;
  }

  /// Grows the output scratch to hold [needVerbs] / [needCoords]; `false` when either exceeds
  /// [maxOutVerbs] / [maxOutCoords] (a hostile or corrupt shape), leaving the scratch untouched.
  bool _growOutput(int needVerbs, int needCoords) {
    if (needVerbs < 0 || needCoords < 0 || needVerbs > maxOutVerbs || needCoords > maxOutCoords) {
      return false;
    }
    if (needVerbs > _verbCap) {
      final nextCap = _grown(_verbCap, needVerbs, maxOutVerbs);
      final next = NativeHeap.zeroed<ffi.Uint8>(nextCap);
      NativeHeap.free(_verbs);
      _verbs = next;
      _verbCap = nextCap;
      _verbView = _verbs.asTypedList(_verbCap);
    }
    if (needCoords > _coordCap) {
      final nextCap = _grown(_coordCap, needCoords, maxOutCoords);
      final next = NativeHeap.zeroed<ffi.Float>(nextCap * 4);
      NativeHeap.free(_coords);
      _coords = next;
      _coordCap = nextCap;
      _coordView = _coords.asTypedList(_coordCap);
    }
    return true;
  }

  @override
  bool resolve(
    Uint8List shapeBytes,
    double x,
    double y,
    double width,
    double height,
    double insetPx, {
    required void Function(double x, double y) moveTo,
    required void Function(double x, double y) lineTo,
    required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
    required void Function() close,
  }) {
    if (_disposed) return false;
    if (_inUse) {
      final tmp = BoxShapeFfiResolver._ephemeral(_api);
      try {
        return tmp.resolve(
          shapeBytes, x, y, width, height, insetPx,
          moveTo: moveTo, lineTo: lineTo, cubicTo: cubicTo, close: close,
        );
      } finally {
        tmp.dispose();
      }
    }
    _inUse = true;
    try {
      if (!_stageShape(shapeBytes)) return false;
      var status = _api.boxShapeResolve(
        _shapeBuf, shapeBytes.length, x, y, width, height, insetPx,
        _verbs, _verbCap, _coords, _coordCap, _counts, _counts + 1,
      );
      if (status == 2) {
        final needV = _counts[0];
        final needC = _counts[1];
        if (!_growOutput(needV, needC)) return false;
        status = _api.boxShapeResolve(
          _shapeBuf, shapeBytes.length, x, y, width, height, insetPx,
          _verbs, _verbCap, _coords, _coordCap, _counts, _counts + 1,
        );
      }
      if (status != 1) return false;
      final vCount = _counts[0];
      final cCount = _counts[1];
      if (vCount <= 0 || vCount > _verbCap || cCount > _coordCap) return false;
      var ci = 0;
      for (var vi = 0; vi < vCount; vi++) {
        switch (_verbView[vi]) {
          case nvPathVerbMoveTo:
            if (ci + 2 > cCount) return false;
            moveTo(_coordView[ci], _coordView[ci + 1]);
            ci += 2;
          case nvPathVerbLineTo:
            if (ci + 2 > cCount) return false;
            lineTo(_coordView[ci], _coordView[ci + 1]);
            ci += 2;
          case nvPathVerbCubicTo:
            if (ci + 6 > cCount) return false;
            cubicTo(
              _coordView[ci], _coordView[ci + 1],
              _coordView[ci + 2], _coordView[ci + 3],
              _coordView[ci + 4], _coordView[ci + 5],
            );
            ci += 6;
          case nvPathVerbClose:
            close();
          default:
            return false;
        }
      }
      return true;
    } finally {
      _inUse = false;
    }
  }

  @override
  bool containsPoint(Uint8List shapeBytes, double px, double py, double width, double height) {
    if (!_stageShape(shapeBytes)) return false;
    return _api.boxShapeContainsPoint(_shapeBuf, shapeBytes.length, px, py, width, height) != 0;
  }

  /// Frees all native scratch buffers (idempotent) and promotes the next live resolver if any.
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    if (_registered) {
      _liveResolvers.remove(this);
      if (identical(nvDefaultBoxShapeResolver, this)) {
        nvSetDefaultBoxShapeResolver(_liveResolvers.isNotEmpty ? _liveResolvers.last : null);
      }
    }
    NativeHeap.free(_shapeBuf);
    _shapeBuf = ffi.nullptr;
    _shapeCap = 0;
    NativeHeap.free(_verbs);
    _verbs = ffi.nullptr;
    _verbCap = 0;
    NativeHeap.free(_coords);
    _coords = ffi.nullptr;
    _coordCap = 0;
    NativeHeap.free(_counts);
    _counts = ffi.nullptr;
  }
}
