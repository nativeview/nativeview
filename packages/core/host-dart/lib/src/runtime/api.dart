/// Validated `dart:ffi` binding of the single `NvRuntimeApi` vtable exported by `libnv_runtime`
/// (`nv_runtime_get_interface`), plus the error type shared by sessions.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import '../codec/key64.dart';
import '../ffi/native_heap.dart';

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
        setLeafMeasurer = vtable.ref.setLeafMeasurer.asFunction();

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
