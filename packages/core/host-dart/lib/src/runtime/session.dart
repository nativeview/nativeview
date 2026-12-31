/// Owned `libnv_runtime` surface: lifecycle, viewport, app attach / NV02 replay / pairing,
/// ticks, input events, hit-testing, scrolling, metrics, and scoped zero-copy scene reads.
///
/// Owner-thread affinity: create, use, and dispose a session on one isolate whose thread never
/// changes (the Flutter UI isolate, or a VM main isolate). The wake listener is the only entry
/// point the runtime may trigger from another thread; it is delivered asynchronously.
library;

import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'event_batch.dart';
import 'environment.dart';
import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart' hide NvLeafMeasureInput;
import '../generated/nv_runtime_abi.generated.dart' as abi show NvLeafMeasureInput;
import '../ffi/hybrid.dart' show HybridArena, checkedNativeBytes, nvSurfaceToken, withNativeScratchSlice;
import '../codec/key64.dart';
import '../scene/leaf_measure.dart';
import '../scene/paragraph_measure.dart';
import '../ffi/native_heap.dart';
import 'api.dart';
import 'router_transport.dart';
import 'service_transport.dart';
import '../scene/reader.dart';
import '../ffi/scene_view.dart';
import '../codec/utf8.dart' show encodeUtf8Into, utf8EncodedLength;
import '../ffi/value_tree.dart' show NvValueTree;

export '../ffi/scene_view.dart' show readScene;

part 'ingress.dart';
part '../ffi/leaf_measurer.dart';
part '../ffi/paragraph_measurer.dart';

final class RuntimeSession {
  /// Creates a surface; throws [RuntimeException] when `create` returns NULL.
  factory RuntimeSession(
    RuntimeApi api, {
    int surfaceId = 1,
    double width = 800,
    double height = 600,
    double scaleFactor = 1,
    int flags = 0,
  }) {
    final config = NativeHeap.zeroed<NvRuntimeConfig>(ffi.sizeOf<NvRuntimeConfig>());
    try {
      config.ref
        ..surfaceId = surfaceId
        ..width = width
        ..height = height
        ..scaleFactor = scaleFactor
        ..flags = flags;
      final handle = api.create(config);
      if (handle.address == 0) {
        throw RuntimeException(NvRuntimeStatus.error, 'create: ${api.lastError()}');
      }
      return RuntimeSession._(api, handle, surfaceId);
    } finally {
      NativeHeap.free(config);
    }
  }

  RuntimeSession._(this.api, this._handle, this.surfaceId) {
    NvServiceRegistry.setDefaultTransport(_defaultTransport = NvRuntimeRouterTransport(api, _handle));
  }

  final RuntimeApi api;
  final int surfaceId;
  NvRuntimeHandle _handle;
  NvRuntimeRouterTransport? _defaultTransport;
  ffi.NativeCallable<NvRuntimeWakeNative>? _wake;
  ffi.NativeCallable<NvRuntimeIntrinsicSizeInvalidatedNative>? _intrinsicSize;
  final Map<Key64, ffi.NativeCallable<NvRuntimeMeasureLeafNative>> _leafMeasurers =
      <Key64, ffi.NativeCallable<NvRuntimeMeasureLeafNative>>{};
  ffi.NativeCallable<NvRuntimeMeasureParagraphNative>? _paragraphMeasure;
  ffi.NativeCallable<NvRuntimeHitTestParagraphNative>? _paragraphHitTest;
  ffi.NativeCallable<NvRuntimeLayoutParagraphPlaceholdersNative>? _paragraphPlaceholders;
  ffi.DynamicLibrary? _appLibrary;

  // One zeroed scratch block holds every fixed-size out-parameter / argument record (8-byte
  // aligned sub-blocks): one allocation per session, one free in [dispose].
  static int _align8(int n) => (n + 7) & ~7;
  static final int _atMetrics = _align8(ffi.sizeOf<NvSceneView>());
  static final int _atStrs = _atMetrics + _align8(ffi.sizeOf<NvRuntimeMetrics>());
  static final int _atBuffer = _atStrs + _align8(2 * ffi.sizeOf<NvStrSlice>());
  static final int _atBatch = _atBuffer + _align8(ffi.sizeOf<NvBufferSlice>());
  static final int _atConstraints = _atBatch + _align8(ffi.sizeOf<NvEventBatch>());
  static final int _atMeasure = _atConstraints + _align8(ffi.sizeOf<NvSizeConstraints>());
  static final int _atTickOutcome = _atMeasure + _align8(ffi.sizeOf<NvSurfaceMeasure>());
  static final int _atSurfaceToken = _atTickOutcome + _align8(ffi.sizeOf<NvTickOutcome>());
  static final int _atMemoryTrimReport = _atSurfaceToken + _align8(ffi.sizeOf<NvSurfaceToken>());
  static final int _atU64 = _atMemoryTrimReport + _align8(ffi.sizeOf<NvMemoryTrimReport>());
  static final int _atGesture = _atU64 + 8;
  static final int _atF32 = _atGesture + _align8(ffi.sizeOf<NvGestureSettings>());
  static final int _atU32 = _atF32 + 8;
  static final int _atLeafTextSlice = _atU32 + 8;
  static final int _atLeafTextOut = _atLeafTextSlice + _align8(ffi.sizeOf<NvStrSlice>());
  static final int _scratchBytes = _atLeafTextOut + 8;

  final ffi.Pointer<ffi.Uint8> _scratch = NativeHeap.zeroed<ffi.Uint8>(_scratchBytes);
  late final ffi.Pointer<NvSceneView> _view = _scratch.cast();
  late final ffi.Pointer<NvRuntimeMetrics> _metrics = (_scratch + _atMetrics).cast();
  late final ffi.Pointer<NvStrSlice> _strs = (_scratch + _atStrs).cast();
  late final ffi.Pointer<NvBufferSlice> _buffer = (_scratch + _atBuffer).cast();
  late final ffi.Pointer<NvEventBatch> _batch = (_scratch + _atBatch).cast();
  late final ffi.Pointer<NvSizeConstraints> _constraints = (_scratch + _atConstraints).cast();
  late final ffi.Pointer<NvSurfaceMeasure> _measure = (_scratch + _atMeasure).cast();
  late final ffi.Pointer<NvTickOutcome> _tickOutcome = (_scratch + _atTickOutcome).cast();
  late final ffi.Pointer<NvSurfaceToken> _surfaceToken = (_scratch + _atSurfaceToken).cast();
  late final ffi.Pointer<NvMemoryTrimReport> _memoryTrimReport = (_scratch + _atMemoryTrimReport).cast();
  late final ffi.Pointer<ffi.Uint64> _outU64 = (_scratch + _atU64).cast();
  late final ffi.Pointer<NvGestureSettings> _gesture = (_scratch + _atGesture).cast();
  late final ffi.Pointer<ffi.Float> _outF32 = (_scratch + _atF32).cast();
  late final ffi.Pointer<ffi.Uint32> _outU32 = (_scratch + _atU32).cast();
  late final ffi.Pointer<NvStrSlice> _leafTextSlice = (_scratch + _atLeafTextSlice).cast();
  late final ffi.Pointer<ffi.Float> _leafTextOut = (_scratch + _atLeafTextOut).cast();
  final NativeBlock _bytes = NativeBlock();
  final NativeBlock _events = NativeBlock();
  final NativeBlock _leafTextBuf = NativeBlock();
  BoxShapeFfiResolver? _boxShapes;
  bool _inScene = false;

  /// Reusable native-scratch `nv_box_shape_*` resolver owned by this session (freed on [dispose]).
  /// Throws [StateError] after [dispose]: a resolver created then would leak its native scratch.
  BoxShapeFfiResolver get boxShapes {
    _live;
    return _boxShapes ??= BoxShapeFfiResolver(api);
  }

  /// Validated reader of the last acquired view and the view bytes it was built from: an
  /// unchanged publication (same frame id, slab pointers, and counts) reuses it, so repeated
  /// paints / hit tests of one frame validate and allocate nothing.
  SceneReader? _reader;
  final Uint8List _readerView = Uint8List(ffi.sizeOf<NvSceneView>());

  bool get isDisposed => _handle.address == 0;

  /// Raw `NvRuntimeHandle` for constructing a [NvRuntimeRouterTransport]; throws if disposed.
  NvRuntimeHandle get rawHandle => _live;

  NvRuntimeHandle get _live {
    if (_handle.address == 0) {
      throw StateError('RuntimeSession($surfaceId) is disposed');
    }
    return _handle;
  }

  /// Registers [onWake] (delivered asynchronously on this isolate) or clears it with `null`.
  ///
  /// The runtime swaps sinks atomically and waits for an in-flight wake of the old one, so the
  /// previous callable closes only after the swap succeeded; a failed swap keeps it installed.
  void setWakeListener(void Function()? onWake) {
    final handle = _live;
    final next =
        onWake == null ? null : ffi.NativeCallable<NvRuntimeWakeNative>.listener((ffi.Pointer<ffi.Void> _) => onWake());
    try {
      api.check(api.setWakeCallback(handle, next?.nativeFunction ?? ffi.nullptr, ffi.nullptr), 'set_wake_callback');
    } on Object {
      next?.close();
      rethrow;
    }
    _wake?.close();
    _wake = next;
  }

  void setViewport(double width, double height, double scaleFactor) =>
      api.check(api.setViewport(_live, width, height, scaleFactor), 'set_viewport');

  /// Installs the OS gesture settings (`set_gesture_settings`); a `0` keeps the
  /// `NvPressPolicy` or `NvGesturePolicy` default and `maxPointers` is clamped to `NvPressPolicy.maxActivePointers`.
  /// Call once and again whenever the OS value changes; [resetGestureSettings] restores defaults.
  void setGestureSettings({
    double touchSlopDp = 0,
    double mouseDragSlopPx = 0,
    int longPressMs = 0,
    int doubleTapMs = 0,
    double minFlingDpS = 0,
    int maxPointers = 0,
  }) {
    _gesture.ref
      ..touchSlopDp = touchSlopDp
      ..mouseDragSlopPx = mouseDragSlopPx
      ..longPressMs = longPressMs
      ..doubleTapMs = doubleTapMs
      ..minFlingDpS = minFlingDpS
      ..maxPointers = maxPointers;
    api.check(api.setGestureSettings(_live, _gesture), 'set_gesture_settings');
  }

  /// Restores every `NvPressPolicy` and `NvGesturePolicy` default.
  void resetGestureSettings() =>
      api.check(api.setGestureSettings(_live, ffi.nullptr), 'set_gesture_settings');

  /// Forwards live OS `prefers-reduced-motion` (`true` = reduce).
  void setReducedMotion(bool reduced) =>
      api.check(api.setReducedMotion(_live, reduced ? 1 : 0), 'set_reduced_motion');

  /// Attaches the module behind [getInterface] (a `nv_get_interface` symbol); replaces any app.
  void attachApp(ffi.Pointer<ffi.NativeFunction<NvGetInterfaceNative>> getInterface, {ffi.DynamicLibrary? keepAlive}) {
    api.check(api.attachAppInterface(_live, getInterface), 'attach_app_interface');
    _appLibrary = keepAlive;
  }

  /// Attaches `nv_get_interface` (or [symbol]) exported by [module].
  void attachAppLibrary(ffi.DynamicLibrary module, {String symbol = 'nv_get_interface'}) =>
      attachApp(lookupAppInterface(module, symbol: symbol), keepAlive: module);

  /// Loads the app cdylib at [path] from a private staged copy and attaches it (`load_app_module`;
  /// a rebuilt file always runs new code). [carryState] moves the running app's dev state into
  /// the new one. A failure leaves the running app untouched.
  void loadAppModule(String path, {bool carryState = false}) {
    final handle = _live;
    api.check(api.loadAppModule(handle, _utf8Args(path).$1, carryState ? 1 : 0), 'load_app_module');
    _appLibrary = null;
  }

  /// Detaches the app (the scene keeps its last frame until new content arrives).
  void detachApp() {
    api.check(api.attachAppInterface(_live, ffi.nullptr), 'attach_app_interface(NULL)');
    _appLibrary = null;
  }

  /// Library kept alive for the attached app, if any.
  ffi.DynamicLibrary? get appLibrary => _appLibrary;

  /// Applies one `NV02` store wire frame (replay / custom transports; rejected while an app or
  /// pair session is attached).
  void submitNv02(Uint8List frame) => api.check(api.submitNv02(_live, _borrow(frame)), 'submit_nv02');

  /// Forwards embedding-host [props] to the attached app (`set_props`, one `NvMapEntry` per
  /// key); `true` when the app re-renders. Throws [RuntimeException] with
  /// [NvRuntimeStatus.unsupported] when the app exposes no component interface.
  bool setProps(Map<String, Object?> props) {
    final handle = _live;
    return HybridArena.using((arena) {
      final entries = props.isEmpty
          ? ffi.Pointer<NvMapEntry>.fromAddress(0)
          : arena.allocStructArray<NvMapEntry>(ffi.sizeOf<NvMapEntry>(), props.length);
      var i = 0;
      for (final MapEntry(:key, :value) in props.entries) {
        final entry = entries[i++];
        arena.writeStrSlice(entry.key, key);
        NvValueTree.writeObject(arena, entry.value, value);
      }
      api.check(api.setProps(handle, entries, props.length, _outU32), 'set_props');
      return _outU32.value != 0;
    });
  }

  /// Drains the events the app emitted since the last drain (`drain_emitted_events`), decoded
  /// into owned [RuntimeEvent]s. Empty when the app exposes no component interface.
  List<RuntimeEvent> drainEmittedEvents() {
    final status = api.drainEmittedEvents(_live, _batch);
    if (status == NvRuntimeStatus.unsupported.code) {
      return const <RuntimeEvent>[];
    }
    api.check(status, 'drain_emitted_events');
    final batch = _batch.ref;
    if (batch.eventCount == 0) {
      return const <RuntimeEvent>[];
    }
    if (batch.events.address == 0) {
      throw RuntimeException(NvRuntimeStatus.error, 'drain_emitted_events: NULL batch with ${batch.eventCount} events');
    }
    if (batch.eventCount > 0xFFFFFFFF ~/ nvEventSize) {
      throw RuntimeException(NvRuntimeStatus.error, 'drain_emitted_events: eventCount ${batch.eventCount} overflows 32 bits');
    }
    final records = batch.events.cast<ffi.Uint8>().asTypedList(batch.eventCount * nvEventSize);
    final arena = checkedNativeBytes(batch.bytes, batch.bytesLen);
    return EventBatch.validateAndDecode(records, arena, copySlices: true);
  }

  /// Canonical payload bytes and kind of published resource [resourceId] (`resource_payload`).
  /// The bytes borrow runtime memory: valid only inside the [withScene] read that fetched them.
  /// `null` for `0`, an id outside `u32`, or an id the current scene does not reference.
  (Key64, Uint8List)? resourcePayload(int resourceId) {
    if (!_inScene) {
      throw StateError('resourcePayload outside withScene');
    }
    if (resourceId <= 0 || resourceId > 0xFFFFFFFF) {
      return null;
    }
    final status = api.resourcePayload(_handle, resourceId, _outU64, _buffer);
    if (status == NvRuntimeStatus.notFound.code) {
      return null;
    }
    api.check(status, 'resource_payload');
    return (key64FromBits(_outU64.value), checkedNativeBytes(_buffer.ref.ptr, _buffer.ref.len));
  }

  /// Owned copy of the app's state snapshot (`snapshot_state`, dev interface).
  Uint8List snapshotState() {
    api.check(api.snapshotState(_live, _buffer), 'snapshot_state');
    return Uint8List.fromList(checkedNativeBytes(_buffer.ref.ptr, _buffer.ref.len));
  }

  /// Restores a [snapshotState] result and schedules a re-render (`restore_state`).
  void restoreState(Uint8List state) => api.check(api.restoreState(_live, _borrow(state)), 'restore_state');

  /// Writes the app's state snapshot to [path] as a crash-atomic `StateFile` tagged
  /// [schemaVersion] (`save_state_file`); `false` when the app has no state.
  bool saveStateFile(String path, int schemaVersion) =>
      _found(api.saveStateFile(_live, _utf8Args(path).$1, schemaVersion), 'save_state_file');

  /// Restores a [saveStateFile] file (`restore_state_file`); `false` when it is missing, corrupt,
  /// or of an older schema (the runtime quarantines / rotates those).
  bool restoreStateFile(String path, int schemaVersion) =>
      _found(api.restoreStateFile(_live, _utf8Args(path).$1, schemaVersion), 'restore_state_file');

  /// Deletes a state file for a cold start (`clear_state_file`; already absent is fine).
  void clearStateFile(String path) => api.check(api.clearStateFile(_live, _utf8Args(path).$1), 'clear_state_file');

  /// Measures the surface under `[minW..maxW] x [minH..maxH]` and `NV_MEASURE_FLAG_*` bits
  /// without mutating committed viewport, layout rects, or published scene state.
  SurfaceMeasure measureSurface({
    double minW = 0,
    double minH = 0,
    double maxW = double.infinity,
    double maxH = double.infinity,
    int flags = nvMeasureFlagDryRun,
  }) {
    _constraints.ref
      ..minW = minW
      ..minH = minH
      ..maxW = maxW
      ..maxH = maxH;
    api.check(api.measureSurface(_live, _constraints, flags, _measure), 'measure_surface');
    final m = _measure.ref;
    return SurfaceMeasure(
      width: m.width,
      height: m.height,
      firstBaseline: m.firstBaseline,
      lastBaseline: m.lastBaseline,
    );
  }

  /// Registers [onInvalidated] (delivered asynchronously on this isolate) when layout-affecting
  /// changes invalidate cached intrinsic surface size, or clears it with `null`.
  void setIntrinsicSizeInvalidatedListener(void Function()? onInvalidated) {
    final handle = _live;
    final next = onInvalidated == null
        ? null
        : ffi.NativeCallable<NvRuntimeIntrinsicSizeInvalidatedNative>.listener(
            (ffi.Pointer<ffi.Void> _) => onInvalidated(),
          );
    try {
      api.check(
        api.setIntrinsicSizeInvalidatedCallback(handle, next?.nativeFunction ?? ffi.nullptr, ffi.nullptr),
        'set_intrinsic_size_invalidated_callback',
      );
    } on Object {
      next?.close();
      rethrow;
    }
    _intrinsicSize?.close();
    _intrinsicSize = next;
  }

  /// Atomically persists the active scene as a Frame-0 `frame0.nv02` file (`false` when empty).
  bool saveFrame0File(String path, {required int appBuildId, required int envHash}) =>
      _found(api.saveFrame0File(_live, _utf8Args(path).$1, appBuildId, envHash), 'save_frame0_file');

  /// Validates and boots a persisted `frame0.nv02` file (`false` on missing, corrupt, or mismatch).
  bool bootFrame0File(String path, {required int appBuildId, required int envHash}) =>
      _found(api.bootFrame0File(_live, _utf8Args(path).$1, appBuildId, envHash), 'boot_frame0_file');

  /// Validates and boots an in-memory `frame0.nv02` envelope buffer (`false` on corrupt/mismatch).
  bool bootFrame0Bytes(Uint8List envelope, {required int appBuildId, required int envHash}) =>
      _found(api.bootFrame0Bytes(_live, _borrow(envelope), appBuildId, envHash), 'boot_frame0_bytes');

  bool _found(int status, String what) {
    if (status == NvRuntimeStatus.notFound.code) {
      return false;
    }
    api.check(status, what);
    return true;
  }

  /// Validates and forwards one `NV_HOT_PATCH` hot patch (`apply_hot_patch`); `true` when it changed the app.
  bool applyHotPatch(Uint8List patch) {
    api.check(api.applyHotPatch(_live, _borrow(patch), _outU32), 'apply_hot_patch');
    return _outU32.value != 0;
  }

  /// Copies [bytes] into the reusable native block, described by [_buffer].
  NvBufferSlice _borrow(Uint8List bytes) {
    if (bytes.isEmpty) {
      return _buffer.ref
        ..ptr = ffi.nullptr
        ..len = 0;
    }
    final block = _bytes.reserve(bytes.length);
    block.asTypedList(bytes.length).setAll(0, bytes);
    return _buffer.ref
      ..ptr = block
      ..len = bytes.length;
  }

  /// Advances one frame by [dtSeconds] (drains app async work and pair frames); `true` when a new
  /// scene was published.
  bool tick(double dtSeconds) {
    api.check(api.tick(_live, dtSeconds, _outU32), 'tick');
    return _outU32.value != 0;
  }

  /// Advances one frame at monotonic [nowMs] via `tick_ex`, returning [TickOutcome].
  TickOutcome tickEx(double dtSeconds, int nowMs) {
    api.check(api.tickEx(_live, dtSeconds, nowMs, _tickOutcome), 'tick_ex');
    final o = _tickOutcome.ref;
    return TickOutcome(changed: o.changed != 0, demand: o.demand, nextTickMs: o.nextTickMs, flags: o.flags);
  }

  /// Dispatches [events] in order as one uniform 64-byte `NvEventBatch`; `true` when the app
  /// requested a re-render. Encodes directly into the session's native staging blocks (0 temp
  /// `Uint8List` allocations or copies).
  bool dispatchEvents(List<RuntimeEvent> events) {
    final handle = _live;
    if (events.isEmpty) {
      return false;
    }
    _stageEventsDirect(events);
    api.check(api.dispatchEvents(handle, _batch.ref, _outU32), 'dispatch_events');
    return _outU32.value != 0;
  }

  /// Dispatches an already-encoded [EventBatch] directly across `dispatch_events`.
  bool dispatchEventBatch(EventBatch batch) => _dispatchBatch(_live, batch);

  /// Dispatches [events] via `dispatch_events_ex`, returning `(changed, disposition)` where
  /// `disposition` is one of `nvInputDisposition*`. Encodes directly into native staging blocks.
  ({bool changed, int disposition, int pointerOutcome}) dispatchEventsEx(List<RuntimeEvent> events) {
    final handle = _live;
    if (events.isEmpty) {
      return (changed: false, disposition: nvInputDispositionPassThrough, pointerOutcome: 0);
    }
    _stageEventsDirect(events);
    api.check(api.dispatchEventsEx(handle, _batch.ref, _outU32, _outU32 + 1), 'dispatch_events_ex');
    final word = _outU32[1];
    return (
      changed: _outU32[0] != 0,
      disposition: word & nvInputDispositionMask,
      pointerOutcome: word & ~nvInputDispositionMask,
    );
  }

  void _stageEventsDirect(List<RuntimeEvent> events) {
    final recBytes = events.length * nvEventSize;
    final evPtr = _events.reserve(recBytes);
    final bytesLen = EventBatch.encodeInto(
      events,
      records: evPtr.asTypedList(recBytes),
      reserveArena: (minCap, preserveLen) {
        final ptr = _bytes.reservePreserve(minCap, preserveLen);
        return ptr.asTypedList(_bytes.capacity);
      },
      defaultSurfaceId: surfaceId,
    );
    _batch.ref
      ..events = evPtr.cast<NvEvent>()
      ..bytes = bytesLen == 0 ? ffi.nullptr : _bytes.ptr
      ..eventCount = events.length
      ..bytesLen = bytesLen;
  }

  /// Dispatches an already-encoded [EventBatch] directly across `dispatch_events_ex`.
  ({bool changed, int disposition, int pointerOutcome}) dispatchEventBatchEx(EventBatch batch) =>
      _dispatchBatchEx(_live, batch);

  void _stageBatch(EventBatch batch) {
    final evBuf = _events.reserve(batch.records.length);
    evBuf.asTypedList(batch.records.length).setAll(0, batch.records);
    final byteBuf = batch.bytes.isEmpty ? ffi.nullptr : _bytes.reserve(batch.bytes.length);
    if (batch.bytes.isNotEmpty) {
      byteBuf.asTypedList(batch.bytes.length).setAll(0, batch.bytes);
    }
    _batch.ref
      ..events = evBuf.cast<NvEvent>()
      ..bytes = byteBuf
      ..eventCount = batch.eventCount
      ..bytesLen = batch.bytes.length;
  }

  bool _dispatchBatch(NvRuntimeHandle handle, EventBatch batch) {
    if (batch.eventCount == 0) {
      return false;
    }
    _stageBatch(batch);
    api.check(api.dispatchEvents(handle, _batch.ref, _outU32), 'dispatch_events');
    return _outU32.value != 0;
  }

  ({bool changed, int disposition, int pointerOutcome}) _dispatchBatchEx(NvRuntimeHandle handle, EventBatch batch) {
    if (batch.eventCount == 0) {
      return (changed: false, disposition: nvInputDispositionPassThrough, pointerOutcome: 0);
    }
    _stageBatch(batch);
    api.check(api.dispatchEventsEx(handle, _batch.ref, _outU32, _outU32 + 1), 'dispatch_events_ex');
    final word = _outU32[1];
    return (
      changed: _outU32[0] != 0,
      disposition: word & nvInputDispositionMask,
      pointerOutcome: word & ~nvInputDispositionMask,
    );
  }

  /// Raw `NodeId` of the deepest event target under `(x, y)`, or `null`.
  int? hitTest(double x, double y) {
    api.check(api.hitTest(_live, x, y, _outU32), 'hit_test');
    final id = _outU32.value;
    return id == 0 ? null : id;
  }

  /// Raw `NodeId` of the deepest painted node under `(x, y)` (`0`: none): the press hit of the
  /// top-layer policy and press focus (the `nativeview_layout::top_layer_press` host contract; it honors
  /// `pointer-events: none`, `visibility: hidden`, transforms, clips and paragraph runs). Throws
  /// [RuntimeException] when the runtime cannot answer (e.g. `busy` inside [withScene]).
  int hitTestPainted(double x, double y) {
    api.check(api.hitTestPainted(_live, x, y, _outU32), 'hit_test_painted');
    return _outU32.value;
  }

  /// Queries the surface's installed `FocusTraversalPolicy` in [direction] (`nvFocusDir*`)
  /// from [currentFocused] (`0`: unfocused), returning `(target, flags)` (`nvFocusTraverseOut*`).
  ({int target, int flags}) focusTraverse(int currentFocused, int direction, {int flags = 0}) {
    api.check(
      api.focusTraverse(_live, currentFocused, direction, flags, _outU32, _outU32 + 1),
      'focus_traverse',
    );
    return (target: _outU32[0], flags: _outU32[1]);
  }

  /// Scrolls container [nodeId] by `(dx, dy)`; returns its clamped offset.
  (double x, double y) scrollBy(int nodeId, double dx, double dy) {
    api.check(api.scrollBy(_live, nodeId, dx, dy, _outF32, _outF32 + 1), 'scroll_by');
    return (_outF32[0], _outF32[1]);
  }

  /// A native scroller has brought container [nodeId] to `(x, y)`; returns where the runtime has it now.
  (double x, double y) scrollTo(int nodeId, double x, double y) {
    api.check(api.scrollTo(_live, nodeId, x, y, _outF32, _outF32 + 1), 'scroll_to');
    return (_outF32[0], _outF32[1]);
  }

  /// UTF-8 copies of [a] and [b] in the reusable byte block, as the two scratch `NvStrSlice`s
  /// (valid until the next call that reuses the block).
  (NvStrSlice, NvStrSlice) _utf8Args(String a, [String b = '']) {
    final la = utf8EncodedLength(a);
    final lb = utf8EncodedLength(b);
    final bytes = _bytes.reserve(la + lb);
    final view = bytes.asTypedList(la + lb);
    encodeUtf8Into(b, view, encodeUtf8Into(a, view, 0));
    final sa = (_strs + 0).ref
      ..ptr = la == 0 ? ffi.nullptr : bytes
      ..len = la;
    final sb = (_strs + 1).ref
      ..ptr = lb == 0 ? ffi.nullptr : bytes + la
      ..len = lb;
    return (sa, sb);
  }

  /// Runs [read] over the current published scene between `scene_acquire` / `scene_release`.
  ///
  /// The reader borrows runtime memory: it (and every list it returns) MUST NOT escape [read].
  /// Not re-entrant: runtime writes (`tick`, events, viewport) inside [read] fail with `busy`.
  T withScene<T>(T Function(SceneReader scene) read) {
    final handle = _live;
    if (_inScene) {
      throw StateError('withScene is not re-entrant');
    }
    api.check(api.sceneAcquire(handle, _view), 'scene_acquire');
    _inScene = true;
    try {
      return read(_currentReader());
    } finally {
      _inScene = false;
      api.check(api.sceneRelease(handle), 'scene_release');
    }
  }

  SceneReader _currentReader() {
    final bytes = _view.cast<ffi.Uint8>().asTypedList(_readerView.length);
    final cached = _reader;
    if (cached != null && _sameBytes(bytes, _readerView)) {
      return cached;
    }
    _reader = null;
    final reader = readScene(_view.ref, validationCache: _validationCache, tablePool: _tablePool);
    _readerView.setAll(0, bytes);
    return _reader = reader;
  }

  /// Validation cache used across [withScene] frames.
  SceneValidationCache get validationCache => _validationCache;

  final SceneValidationCache _validationCache = SceneValidationCache();
  final SceneTablePool _tablePool = SceneTablePool();
  final Set<NvRuntimeRouterTransport> _routerTransports = <NvRuntimeRouterTransport>{};

  static bool _sameBytes(Uint8List a, Uint8List b) {
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  /// Destroys the surface and frees every native block (idempotent). Throws [StateError] inside
  /// [withScene]: the borrowed scene and the view block must outlive the read.
  void dispose() {
    if (_inScene) throw StateError('RuntimeSession.dispose inside withScene');
    if (_handle.address == 0) return;
    if (_defaultTransport case final tx?) {
      _defaultTransport = null;
      NvServiceRegistry.clearDefaultTransportIf(tx);
      tx.dispose();
    }
    // Dispose child router transports BEFORE destroying `_handle` so no transport holds a
    // dangling `NvRuntimeHandle` or active native listener.
    for (final tx in List<NvRuntimeRouterTransport>.of(_routerTransports)) {
      tx.dispose();
    }
    _routerTransports.clear();
    _reader = null;
    _validationCache.reset();
    _tablePool.reset();
    // Unregister before `destroy` (drains in-flight wakes), then close native trampolines.
    if (_wake != null) api.setWakeCallback(_handle, ffi.nullptr, ffi.nullptr);
    if (_intrinsicSize != null) api.setIntrinsicSizeInvalidatedCallback(_handle, ffi.nullptr, ffi.nullptr);
    clearAllLeafMeasurers();
    if (_paragraphPlaceholders != null) _installPlaceholderMeasurerSlot(_handle, ffi.nullptr);
    if (_paragraphMeasure != null) api.setParagraphMeasurer(_handle, ffi.nullptr, ffi.nullptr, ffi.nullptr);
    api.setHostEventCallback(_handle, ffi.nullptr, ffi.nullptr);
    api.setHostCallbacks(_handle, ffi.nullptr);
    api.destroy(_handle);
    _handle = ffi.nullptr;
    _closeParagraphMeasurer();
    _wake?.close(); _wake = null;
    _intrinsicSize?.close(); _intrinsicSize = null;
    _appLibrary = null;
    NativeHeap.free(_scratch);
    _bytes.free(); _events.free(); _leafTextBuf.free();
    _boxShapes?.dispose(); _boxShapes = null;
  }
}
