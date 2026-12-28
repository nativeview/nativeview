part of 'session.dart';

/// Snapshot of `NvRuntimeMetrics`.
final class RuntimeMetrics {
  const RuntimeMetrics({
    required this.frameId,
    required this.reconcileUs,
    required this.layoutUs,
    required this.publishUs,
    required this.wireBytesRx,
    required this.wireBytesTx,
    required this.liveNodes,
    required this.dirtyNodes,
    required this.pairConnected,
  });

  final int frameId, reconcileUs, layoutUs, publishUs, wireBytesRx, wireBytesTx;
  final int liveNodes, dirtyNodes;
  final bool pairConnected;
}

/// Snapshot of `NvSurfaceMeasure` returned by `RuntimeSession.measureSurface`.
final class SurfaceMeasure {
  const SurfaceMeasure({
    required this.width,
    required this.height,
    required this.firstBaseline,
    required this.lastBaseline,
  });

  final double width, height, firstBaseline, lastBaseline;
}

/// Snapshot of `NvTickOutcome` returned by `RuntimeSession.tickEx`.
final class TickOutcome {
  const TickOutcome({
    required this.changed,
    required this.demand,
    required this.nextTickMs,
    this.flags = 0,
  });

  final bool changed;
  final int demand, nextTickMs, flags;
}

/// Snapshot of `NvMemoryTrimReport` returned by `RuntimeSession.notifyMemoryPressure`.
final class MemoryTrimReport {
  const MemoryTrimReport({
    required this.participantsNotified,
    required this.bytesFreed,
    required this.entriesEvicted,
  });

  final int participantsNotified, bytesFreed, entriesEvicted;
}

/// Host-service ingress of a [RuntimeSession]: the `NV_IFACE_HOST = 5` callback table, host
/// requests / push events / channels, and the Direct-FFI registry, event hub and async slab.
extension RuntimeSessionHost on RuntimeSession {
  static final Uint8List _emptyBytes = Uint8List(0);

  /// Installs or clears (`ffi.nullptr`) the host's `NV_IFACE_HOST = 5` callback table.
  void setHostCallbacks(ffi.Pointer<NvHostCallbacks> callbacks) =>
      api.check(api.setHostCallbacks(_live, callbacks), 'set_host_callbacks');

  /// Completes an asynchronous `Pending` host request and triggers the runtime wake callback.
  void completeHostRequest(int requestId, int status, [Uint8List? payload]) => api.check(
        api.completeHostRequest(_live, requestId, status, _borrow(payload ?? _emptyBytes)),
        'complete_host_request',
      );

  /// Enqueues an unsolicited host push event and triggers the runtime wake callback.
  void pushHostEvent(int serviceId, int eventId, [Uint8List? payload]) => api.check(
        api.pushHostEvent(_live, serviceId, eventId, _borrow(payload ?? _emptyBytes)),
        'push_host_event',
      );

  /// Reports this host's [toolkit] (`nvHostToolkit*`) and the [tableKeys] of every module leaf it
  /// registers ([encodeHostEnvironment]); the runtime keeps the latest report (repeats are no-ops)
  /// and replays it to every app it attaches, before the app's first render.
  void pushHostEnvironment(int toolkit, List<Key64> tableKeys) =>
      pushHostEvent(nvServiceWindow, nvEventWindowHostEnvironment, encodeHostEnvironment(toolkit, tableKeys));

  /// Pushes `NV_EVENT_WINDOW_SAFE_AREA_INSETS` (`16` bytes LE).
  void pushSafeAreaInsets(double top, double right, double bottom, double left) =>
      pushHostEvent(nvServiceWindow, nvEventWindowSafeAreaInsets, encodeSafeAreaInsets(top, right, bottom, left));

  /// Pushes an `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` ([encodeDisplayCutoutReport]).
  void pushDisplayCutoutReport(Uint8List payload) =>
      pushHostEvent(nvServiceWindow, nvEventWindowDisplayCutoutReport, payload);

  /// Pushes `NV_EVENT_WINDOW_DISPLAY_CORNERS` (`20` bytes LE).
  void pushDisplayCorners(NvDisplayCornerRadiiData corners) =>
      pushHostEvent(nvServiceWindow, nvEventWindowDisplayCorners, corners.encodeLeBytes());

  /// Enqueues an inbound host channel message and triggers the runtime wake callback.
  void publishHostChannel(int channelId, {int flags = 0, Uint8List? payload}) => api.check(
        api.publishHostChannel(_live, channelId, flags, _borrow(payload ?? _emptyBytes)),
        'publish_host_channel',
      );

  /// Registers a `NvMod<Name>HostOps` table in the non-reloaded global direct host registry.
  int registerHostOps(int interfaceId, int schemaHash, ffi.Pointer<ffi.Void> ops, int opsSize) =>
      api.registerHostOps(interfaceId, schemaHash, ops, opsSize);

  /// Unregisters a previously registered `NvMod<Name>HostOps` table (drains active leases).
  bool unregisterHostOps(int interfaceId, int schemaHash, ffi.Pointer<ffi.Void> ops) =>
      api.unregisterHostOps(interfaceId, schemaHash, ops) != 0;

  /// Looks up a registered `NvMod<Name>HostOps` pointer (`ffi.nullptr` when absent).
  ffi.Pointer<ffi.Void> getHostOps(int interfaceId, int schemaHash, int expectedSize) =>
      api.getHostOps(interfaceId, schemaHash, expectedSize);

  /// Emits a Direct-FFI push event into `DirectEventHub` (pass `(0, 0)` target to broadcast).
  ///
  /// Uses a scoped [HybridArena] (and zero allocation when [payload] is empty) so re-entrant
  /// calls from synchronous Direct-FFI host callbacks never alias this session's shared scratch
  /// buffer.
  int directEventEmit(
    int targetSurfaceId,
    int targetReloadGen,
    int serviceId,
    int eventId, {
    int flags = 0,
    Uint8List? payload,
  }) {
    _live;
    final token = nvSurfaceToken(surfaceId: targetSurfaceId, reloadGen: targetReloadGen);
    if (payload == null || payload.isEmpty) {
      return api.directEventEmit(
        ffi.nullptr,
        token,
        serviceId,
        eventId,
        flags,
        ffi.nullptr,
        0,
      );
    }
    return withNativeScratchSlice<int>(
      payload,
      (ptr, len) => api.directEventEmit(
        ffi.nullptr,
        token,
        serviceId,
        eventId,
        flags,
        ptr,
        len,
      ),
    );
  }

  /// Non-reloaded `DirectEventHub` push-event sink for generated `emit*` helpers.
  NvDirectEventSink get directEventSink {
    _live;
    return api.directEventSink;
  }

  /// Completes an in-flight Direct-FFI async request in `DirectAsyncSlab` (stale/duplicate IDs are no-ops).
  ///
  /// Uses a scoped [HybridArena] (and zero allocation when [payload] is empty) so re-entrant
  /// calls from synchronous Direct-FFI host callbacks never alias this session's shared scratch
  /// buffer.
  void directAsyncDone(int requestId, int status, [Uint8List? payload]) {
    _live;
    if (payload == null || payload.isEmpty) {
      api.directAsyncDone(ffi.nullptr, requestId, status, ffi.nullptr, 0);
      return;
    }
    withNativeScratchSlice<void>(
      payload,
      (ptr, len) => api.directAsyncDone(ffi.nullptr, requestId, status, ptr, len),
    );
  }

  /// Active attached app's `(surfaceId, reloadGen)` token (`(0, 0)` when detached).
  (int surfaceId, int reloadGen) directSurfaceToken() {
    api.check(api.directSurfaceToken(_live, _surfaceToken), 'direct_surface_token');
    return (_surfaceToken.ref.surfaceId, _surfaceToken.ref.reloadGen);
  }

  /// Active attached app's canonical `NvSurfaceToken` struct (`(0, 0)` when detached).
  NvSurfaceToken directSurfaceTokenStruct() {
    final (sid, gen) = directSurfaceToken();
    return ffi.Struct.create<NvSurfaceToken>()
      ..surfaceId = sid
      ..reloadGen = sid == 0 ? 0 : gen;
  }

  RuntimeMetrics metrics() {
    api.check(api.getMetrics(_live, _metrics), 'get_metrics');
    final m = _metrics.ref;
    return RuntimeMetrics(
      frameId: m.frameId,
      reconcileUs: m.reconcileUs,
      layoutUs: m.layoutUs,
      publishUs: m.publishUs,
      wireBytesRx: m.wireBytesRx,
      wireBytesTx: m.wireBytesTx,
      liveNodes: m.liveNodes,
      dirtyNodes: m.dirtyNodes,
      pairConnected: m.pairConnected != 0,
    );
  }

  /// Broadcasts OS memory pressure ([NvMemoryPressureLevel]) to this surface's `MemoryPressureHub`.
  MemoryTrimReport notifyMemoryPressure(NvMemoryPressureLevel level) =>
      notifyMemoryPressureCode(level.code);

  /// Broadcasts a raw `NV_MEMORY_PRESSURE_*` level code (`1=Moderate`, `2=Background`, `3=Critical`).
  MemoryTrimReport notifyMemoryPressureCode(int levelCode) {
    final safeCode = (levelCode < 0 || levelCode > 255) ? 0 : levelCode;
    api.check(api.notifyMemoryPressure(_live, safeCode, _memoryTrimReport), 'notify_memory_pressure');
    final r = _memoryTrimReport.ref;
    return MemoryTrimReport(
      participantsNotified: r.participantsNotified,
      bytesFreed: r.bytesFreed,
      entriesEvicted: r.entriesEvicted,
    );
  }

  /// Connects the embedded pairing client to [uri] (`nv://host:port` / `quic://…`). On success
  /// the runtime has atomically replaced (and dropped) any attached local app, so its library is
  /// released too; a failure leaves the app running.
  void pairConnect(String uri, {String token = ''}) {
    final handle = _live;
    final (u, t) = _utf8Args(uri, token);
    api.check(api.pairConnect(handle, u, t), 'pair_connect');
    _appLibrary = null;
  }

  void pairDisconnect() => api.check(api.pairDisconnect(_live), 'pair_disconnect');

  bool get isPairConnected => api.pairIsConnected(_live) != 0;

  /// Creates an [NvRuntimeRouterTransport] bound to this session (automatically disposed when
  /// [RuntimeSession.dispose] runs so child transports never dereference a destroyed handle).
  NvRuntimeRouterTransport routerTransport({int? ownerTag}) {
    late final NvRuntimeRouterTransport tx;
    tx = NvRuntimeRouterTransport(
      api,
      _live,
      ownerTag: ownerTag,
      onDispose: () => _routerTransports.remove(tx),
    );
    _routerTransports.add(tx);
    return tx;
  }
}
