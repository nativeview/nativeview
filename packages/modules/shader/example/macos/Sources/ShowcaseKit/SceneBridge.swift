import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import NativeViewShaderSwiftUI
import NativeViewSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Per-instance in-memory scene state backing `NvSceneCanvasView` + `NvShaderSwiftUIPaintComponent`
/// without requiring an external `libnv_runtime` dynamic library.
internal final class SceneState: @unchecked Sendable {
    internal static let sourceResourceId: UInt32 = 1
    internal static let uniformsResourceId: UInt32 = 2

    struct TableBuffer {
        let key: Key64
        let slot: UInt32
        let words: Int
        let sparse: Bool
        var rows: [UInt32] = []
        var owners: [UInt32] = []
    }

    private let lock = NSLock()
    private var rows: [NvNodeRow] = [NvNodeRow()]
    private var rects: [NvLayoutRect] = [NvLayoutRect()]
    private var children: [UInt32] = []
    private var tables: [TableBuffer] = []
    private var dirtyResources: [UInt32] = []
    private var lastSourceBytes: [UInt8] = []
    private var lastUniformBytes: [UInt8] = []
    private var resourceEntries: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    private var frameId: UInt64 = 0
    private var publishedSnapshot: PublishedSnapshot?
    private var borrowedSnapshotsByThread: [UInt: [PublishedSnapshot]] = [:]
    private var activeBorrowCount: Int = 0
    private var retiredSnapshots: [PublishedSnapshot] = []
    private var onSceneReleased: (@Sendable () -> Void)?

    private static func currentThreadKey() -> UInt {
        UInt(bitPattern: pthread_self())
    }

    internal enum ResourceLookupResult {
        case notBorrowed
        case notFound
        case found(kind: UInt64, slice: NvBufferSlice)
    }

    internal var activeBorrowCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return activeBorrowCount
    }

    internal var retiredSnapshotCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return retiredSnapshots.count
    }

    func setOnSceneReleased(_ handler: (@Sendable () -> Void)?) {
        lock.lock()
        onSceneReleased = handler
        lock.unlock()
    }

    func rebuild(config: ShaderShowcaseConfig, stageSize: CGSize, customSourceBytes: [UInt8]? = nil) {
        lock.lock()
        defer { lock.unlock() }

        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        tables = []
        dirtyResources = []
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let srcBytes = customSourceBytes ?? CustomShaderSources.encodedPlasmaSource()
        let uniformBytes = config.encodedUniformBytes()

        if srcBytes != lastSourceBytes || resourceEntries[Self.sourceResourceId] == nil {
            resourceEntries[Self.sourceResourceId] = (NvShaderTables.Shader.sourceResourceKind.value, srcBytes)
            lastSourceBytes = srcBytes
            dirtyResources.append(Self.sourceResourceId)
        }
        if uniformBytes != lastUniformBytes || resourceEntries[Self.uniformsResourceId] == nil {
            resourceEntries[Self.uniformsResourceId] = (NvShaderTables.Shader.uniformsResourceKind.value, uniformBytes)
            lastUniformBytes = uniformBytes
            dirtyResources.append(Self.uniformsResourceId)
        }

        let width = max(1, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : ShaderShowcaseConfig.stageSize.width)
        let height = max(1, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : ShaderShowcaseConfig.stageSize.height)

        let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
        editVisual(root) { w in
            Self.put(&w, NvTables.Visual.background, Rgba.pack(15, 23, 42, 255))
        }

        let shaderNode = addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
        let radius = config.clipToBounds
            ? Float(min(max(config.cornerRadius, 0), min(width, height) * 0.5))
            : Float(0)
        editVisual(shaderNode) { w in
            Self.put(&w, NvTables.Visual.borderRadius, radius.bitPattern)
            Self.put(&w, NvTables.Visual.cornerCurve, config.cornerCurve.wireValue.rawValue)
            Self.put(&w, NvTables.Visual.borderWidth, Float(1.5).bitPattern)
            Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(148, 163, 184, 96))
        }
        editTable(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: !NvShaderTables.Shader.dense,
            defaults: NvShaderTables.Shader.defaults,
            shaderNode,
            primary: true
        ) { w in
            Self.put(&w, NvShaderTables.Shader.preset, config.mode.preset.rawValue)
            Self.put(
                &w,
                NvShaderTables.Shader.source,
                config.mode == .customPlasma ? Self.sourceResourceId : 0
            )
            Self.put(&w, NvShaderTables.Shader.uniforms, Self.uniformsResourceId)
            Self.put(&w, NvShaderTables.Shader.timeS, config.sanitizedTimeS.bitPattern)
            Self.put(&w, NvShaderTables.Shader.shaderFlags, config.shaderFlags.rawValue)
        }

        setChildren(root, [shaderNode])
    }

    func bumpFrame() {
        lock.lock()
        defer { lock.unlock() }
        dirtyResources = []
        frameId &+= 1
        if frameId == 0 { frameId = 1 }
    }

    func acquireScene() -> NvSceneView {
        let droppedOld: PublishedSnapshot?
        let view: NvSceneView
        let threadKey = Self.currentThreadKey()
        lock.lock()
        let (snapshot, old) = ensurePublishedLocked()
        droppedOld = old
        borrowedSnapshotsByThread[threadKey, default: []].append(snapshot)
        activeBorrowCount += 1
        view = snapshot.view
        lock.unlock()
        withExtendedLifetime(droppedOld) {}
        return view
    }

    func releaseScene() -> Int32 {
        let released: PublishedSnapshot
        let retiredToDrop: [PublishedSnapshot]
        let callback: (@Sendable () -> Void)?
        let threadKey = Self.currentThreadKey()
        lock.lock()
        guard var threadStack = borrowedSnapshotsByThread.removeValue(forKey: threadKey), !threadStack.isEmpty else {
            lock.unlock()
            return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        }
        released = threadStack.removeLast()
        if !threadStack.isEmpty {
            borrowedSnapshotsByThread[threadKey] = threadStack
        }
        activeBorrowCount -= 1
        if activeBorrowCount == 0, !retiredSnapshots.isEmpty {
            retiredToDrop = retiredSnapshots
            retiredSnapshots.removeAll(keepingCapacity: true)
        } else {
            retiredToDrop = []
        }
        callback = onSceneReleased
        lock.unlock()
        withExtendedLifetime((released, retiredToDrop)) {}
        callback?()
        return 0
    }

    func resourcePayload(id: UInt32) -> ResourceLookupResult {
        let threadKey = Self.currentThreadKey()
        lock.lock()
        defer { lock.unlock() }
        guard let active = borrowedSnapshotsByThread[threadKey]?.last else {
            return .notBorrowed
        }
        guard let payload = active.resourcePayload(id: id) else {
            return .notFound
        }
        return .found(kind: payload.kind, slice: payload.slice)
    }

    private func ensurePublishedLocked() -> (snapshot: PublishedSnapshot, droppedOld: PublishedSnapshot?) {
        if let current = publishedSnapshot, current.frameId == frameId {
            return (current, nil)
        }
        var droppedOld: PublishedSnapshot?
        if let old = publishedSnapshot {
            if activeBorrowCount > 0 {
                retiredSnapshots.append(old)
            } else {
                droppedOld = old
            }
        }
        let next = PublishedSnapshot(
            frameId: frameId,
            rows: rows,
            rects: rects,
            children: children,
            tables: tables,
            dirtyResources: dirtyResources,
            resourceEntries: resourceEntries
        )
        publishedSnapshot = next
        return (next, droppedOld)
    }

    private func addNode(parent: NodeId, rect: CGRect) -> NodeId {
        var r = NvNodeRow()
        r.parent = parent.raw
        r.primary_slot = 0xFF
        r.flags = 1
        rows.append(r)
        rects.append(NvLayoutRect(
            x: Float(rect.minX),
            y: Float(rect.minY),
            width: Float(rect.width),
            height: Float(rect.height)
        ))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    private func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    private func editVisual(_ id: NodeId, _ body: (inout [UInt32]) -> Void) {
        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            id,
            body
        )
    }

    private func editTable(
        _ key: Key64,
        words: Int,
        sparse: Bool,
        defaults: [UInt32],
        _ id: NodeId,
        primary: Bool = false,
        _ body: (inout [UInt32]) -> Void
    ) {
        let ti = tables.firstIndex(where: { $0.key == key }) ?? {
            tables.append(TableBuffer(key: key, slot: UInt32(tables.count), words: words, sparse: sparse))
            return tables.count - 1
        }()
        let slot = tables[ti].slot
        let bit = UInt32(1) << (slot & 31)
        switch slot >> 5 {
        case 0: rows[id.index].table_set.0 |= bit
        case 1: rows[id.index].table_set.1 |= bit
        case 2: rows[id.index].table_set.2 |= bit
        default: rows[id.index].table_set.3 |= bit
        }
        if primary && slot < 128 { rows[id.index].primary_slot = UInt8(slot) }
        var row = defaults
        body(&row)
        if sparse {
            if let existing = tables[ti].owners.firstIndex(of: id.raw) {
                tables[ti].rows.replaceSubrange(existing * words..<(existing + 1) * words, with: row)
            } else {
                tables[ti].owners.append(id.raw)
                tables[ti].rows.append(contentsOf: row)
            }
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need {
                tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count))
            }
            tables[ti].rows.replaceSubrange(id.index * words..<(id.index + 1) * words, with: row)
        }
    }

    private static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
        let mask: UInt32 = f.bits >= 32 ? .max : ((1 << UInt32(f.bits)) - 1) << UInt32(f.shift)
        let enc: UInt32
        switch f.opt {
        case .required, .zeroNiche: enc = v
        case .plusOne: enc = v &+ 1
        case .bit0Present: enc = (v << 1) | 1
        case .tagXor: enc = v ^ (f.kind == .length ? 0b11 : 0xC000)
        case .wideBit:
            row[Int(f.valWord)] = v
            enc = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((enc << UInt32(f.shift)) & mask)
    }
}

/// Thread-safe registry mapping `NvRuntimeSession` opaque handles to per-surface `SceneState` instances.
private final class RuntimeRegistry: @unchecked Sendable {
    static let shared = RuntimeRegistry()

    private let lock = NSLock()
    private var nextSurfaceId: UInt32 = 200
    private var states: [UInt32: SceneState] = [:]

    func allocate() -> (surfaceId: UInt32, state: SceneState) {
        lock.lock()
        defer { lock.unlock() }
        let id = nextSurfaceId
        nextSurfaceId &+= 1
        let state = SceneState()
        states[id] = state
        return (id, state)
    }

    func state(forSurface surfaceId: UInt32) -> SceneState? {
        lock.lock()
        defer { lock.unlock() }
        return states[surfaceId]
    }

    func remove(surfaceId: UInt32) {
        lock.lock()
        states.removeValue(forKey: surfaceId)
        lock.unlock()
    }

    @MainActor
    static let runtimeApi: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { cfg in
            let sid = cfg?.pointee.surface_id ?? 0
            return UnsafeMutableRawPointer(bitPattern: max(1, Int(sid)))
        }
        a.destroy = { handle in
            if let handle {
                RuntimeRegistry.shared.remove(surfaceId: UInt32(UInt(bitPattern: handle)))
            }
        }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { _, _, ch in ch?.pointee = 0; return 0 }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scene_acquire = { handle, out in
            guard let handle,
                  let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle,
                  let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            return state.releaseScene()
        }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, ch in ch?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NvEventBatch(); return 0 }
        a.apply_hot_patch = { _, _, ch in ch?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { handle, id, kind, out in
            guard let handle else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            guard let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))) else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            switch state.resourcePayload(id: id) {
            case .notBorrowed:
                return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            case .notFound:
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            case .found(let resKind, let slice):
                kind?.pointee = resKind
                out.pointee = slice
                return 0
            }
        }
        a.load_app_module = { _, _, _ in 0 }
        a.save_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { _, _ in 0 }
        a.measure_surface = { _, _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.save_frame0_file = { _, _, _, _ in 0 }
        a.boot_frame0_file = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.boot_frame0_bytes = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.set_host_callbacks = { _, _ in 0 }
        a.complete_host_request = { _, _, _, _ in 0 }
        a.push_host_event = { _, _, _, _ in 0 }
        a.publish_host_channel = { _, _, _, _ in 0 }
        a.register_host_ops = { _, _, _, _ in 0 }
        a.unregister_host_ops = { _, _, _ in 1 }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in 0 }
        a.direct_surface_token = { _, out in out?.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1); return 0 }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        a.focus_traverse = { _, _, _, _, outTarget, outFlags in
            outTarget?.pointee = 0
            outFlags?.pointee = 0
            return 0
        }
        a.dispatch_events_ex = { _, _, changed, disposition in
            changed?.pointee = 0
            disposition?.pointee = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
            return 0
        }
        a.tick_ex = { _, _, _, outOutcome in
            outOutcome?.pointee = NvTickOutcome(
                changed: 0,
                demand: UInt32(NV_TICK_DEMAND_IDLE),
                next_tick_ms: 0,
                flags: 0
            )
            return 0
        }
        a.set_gesture_settings = { _, _ in 0 }
        a.set_reduced_motion = { _, _ in 0 }
        a.add_tick_hook = { _, _, _, outId in outId?.pointee = 1; return 0 }
        a.remove_tick_hook = { _, _ in 0 }
        a.set_leaf_measurer = { _, _, _, _ in 0 }
        a.notify_memory_pressure = { _, _, outReport in
            outReport?.pointee = NvMemoryTrimReport()
            return 0
        }
        let ptr = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}

/// Published snapshot of renderer + paint component metrics shown in `diagnosticsPanel`.
public struct ShaderDiagnosticsSnapshot: Equatable, Sendable {
    public let gpuRenders: UInt64
    public let cpuFallbackRenders: UInt64
    public let cachedPipelines: Int
    public let pooledTextures: Int
    public let cachedFrameCount: Int

    public init(
        gpuRenders: UInt64 = 0,
        cpuFallbackRenders: UInt64 = 0,
        cachedPipelines: Int = 0,
        pooledTextures: Int = 0,
        cachedFrameCount: Int = 0
    ) {
        self.gpuRenders = gpuRenders
        self.cpuFallbackRenders = cpuFallbackRenders
        self.cachedPipelines = cachedPipelines
        self.pooledTextures = pooledTextures
        self.cachedFrameCount = cachedFrameCount
    }
}

private final class DiagnosticsWakeBox: @unchecked Sendable {
    private let lock = NSLock()
    private var pending = false
    weak var bridge: ShaderShowcaseSceneBridge?

    func trigger() {
        lock.lock()
        if pending {
            lock.unlock()
            return
        }
        pending = true
        lock.unlock()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.lock.lock()
            self.pending = false
            self.lock.unlock()
            MainActor.assumeIsolated {
                self.bridge?.refreshDiagnostics()
            }
        }
    }
}

/// Bridges `ShaderShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvShaderSwiftUIPaintComponent` and `NvShaderMetalRenderer` (real Metal GPU rendering).
@MainActor
public final class ShaderShowcaseSceneBridge: ObservableObject {
    public let renderer: NvShaderMetalRenderer
    public let paintComponent: NvShaderSwiftUIPaintComponent
    public let controller: NvSurfaceController
    @Published public private(set) var diagnostics = ShaderDiagnosticsSnapshot()
    internal let state: SceneState
    internal let surfaceId: UInt32
    private let diagnosticsWakeBox = DiagnosticsWakeBox()
    private var lastSize: CGSize = ShaderShowcaseConfig.stageSize

    public init(
        initialConfig: ShaderShowcaseConfig = ShaderShowcaseConfig(),
        renderer: NvShaderMetalRenderer = NvShaderMetalRenderer()
    ) throws {
        let allocated = RuntimeRegistry.shared.allocate()
        self.surfaceId = allocated.surfaceId
        self.state = allocated.state
        self.renderer = renderer
        self.paintComponent = NvShaderSwiftUIPaintComponent(renderer: renderer, maxCachedFrames: 32)
        self.state.rebuild(config: initialConfig, stageSize: ShaderShowcaseConfig.stageSize)
        let registry = NvSwiftUIComponentRegistry([paintComponent])
        do {
            self.controller = try NvSurfaceController(
                surfaceId: allocated.surfaceId,
                getInterface: showcaseNoAppInterface,
                runtimeApi: RuntimeRegistry.runtimeApi,
                components: registry
            )
        } catch {
            RuntimeRegistry.shared.remove(surfaceId: allocated.surfaceId)
            throw error
        }
        self.diagnosticsWakeBox.bridge = self
        let wakeBox = self.diagnosticsWakeBox
        self.state.setOnSceneReleased { wakeBox.trigger() }
        self.controller.store.sync()
        self.refreshDiagnostics()
    }

    public func update(
        config: ShaderShowcaseConfig,
        stageSize: CGSize? = nil,
        customSourceBytes: [UInt8]? = nil
    ) {
        if let stageSize, stageSize.width > 0, stageSize.height > 0 {
            lastSize = stageSize
        }
        state.rebuild(config: config, stageSize: lastSize, customSourceBytes: customSourceBytes)
        controller.store.sync()
        refreshDiagnostics()
    }

    /// Triggers a redraw without resetting the node's monotonic animation clock.
    public func requestAnimationTick() {
        state.bumpFrame()
        controller.store.sync()
        refreshDiagnostics()
    }

    /// Synchronizes `@Published diagnostics` with the latest renderer and frame-cache counters.
    public func refreshDiagnostics() {
        let currentStats = renderer.stats
        let next = ShaderDiagnosticsSnapshot(
            gpuRenders: currentStats.gpuRenders,
            cpuFallbackRenders: currentStats.cpuFallbackRenders,
            cachedPipelines: currentStats.cachedPipelines,
            pooledTextures: currentStats.pooledTextures,
            cachedFrameCount: paintComponent.cachedFrameCount
        )
        if diagnostics != next {
            diagnostics = next
        }
    }

    public var isMetalAvailable: Bool {
        renderer.isMetalAvailable
    }

    public var stats: NvShaderMetalRenderer.Stats {
        renderer.stats
    }

    public var cachedFrameCount: Int {
        paintComponent.cachedFrameCount
    }

    internal static var runtimeApiForTesting: NvRuntimeApi {
        RuntimeRegistry.runtimeApi.pointee
    }

    internal func rawResourcePayloadStatusForTesting(id: UInt32) -> Int32 {
        var kind: UInt64 = 0
        var slice = NvBufferSlice(ptr: nil, len: 0)
        return RuntimeRegistry.runtimeApi.pointee.resource_payload(
            UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId))),
            id,
            &kind,
            &slice
        )
    }

    internal func rawResourcePayloadNullOutStatusForTesting(id: UInt32) -> Int32 {
        var kind: UInt64 = 0
        return RuntimeRegistry.runtimeApi.pointee.resource_payload(
            UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId))),
            id,
            &kind,
            nil
        )
    }
}
