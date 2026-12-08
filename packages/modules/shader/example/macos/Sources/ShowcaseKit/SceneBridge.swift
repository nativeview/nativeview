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
private final class SceneState: @unchecked Sendable {
    private static let pageLen = Int(nvRowIndexPageLen)
    private static let sourceResourceId: UInt32 = 1
    private static let uniformsResourceId: UInt32 = 2

    struct TableBuffer {
        let key: Key64
        let slot: UInt32
        let words: Int
        let sparse: Bool
        var rows: [UInt32] = []
        var owners: [UInt32] = []
    }

    private struct PinnedResource {
        let kind: UInt64
        let ptr: UnsafeMutablePointer<UInt8>?
        let len: Int
    }

    private let lock = NSLock()
    private var rows: [NvNodeRow] = [NvNodeRow()]
    private var rects: [NvLayoutRect] = [NvLayoutRect()]
    private var children: [UInt32] = []
    private var tables: [TableBuffer] = []
    private var dirtyResources: [UInt32] = []
    private var lastSourceBytes: [UInt8] = []
    private var lastUniformBytes: [UInt8] = []
    private var pinnedResources: [UInt32: PinnedResource] = [:]
    private var frameId: UInt64 = 0
    private var publishedFrameId: UInt64 = 0
    private var cachedSceneView: NvSceneView?
    private var pinned: [UnsafeMutableRawPointer] = []
    private var tableViews: [NvTableView] = []
    private var facts = SceneFactsTable<NvSceneFact>(nodeCapacity: 0) {
        NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }

    deinit {
        lock.lock()
        for ptr in pinned { ptr.deallocate() }
        pinned.removeAll()
        for res in pinnedResources.values { res.ptr?.deallocate() }
        pinnedResources.removeAll()
        lock.unlock()
    }

    func rebuild(config: ShaderShowcaseConfig, stageSize: CGSize, customSourceBytes: [UInt8]? = nil) {
        lock.lock()
        defer { lock.unlock() }

        for ptr in pinned { ptr.deallocate() }
        pinned.removeAll()
        tableViews.removeAll()
        cachedSceneView = nil
        publishedFrameId = 0
        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        tables = []
        dirtyResources = []
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let srcBytes = customSourceBytes ?? CustomShaderSources.encodedPlasmaSource()
        let uniformBytes = config.encodedUniformBytes()

        if srcBytes != lastSourceBytes {
            replaceResource(id: Self.sourceResourceId, kind: NvShaderTables.Shader.sourceResourceKind.value, bytes: srcBytes)
            lastSourceBytes = srcBytes
            dirtyResources.append(Self.sourceResourceId)
        }
        if uniformBytes != lastUniformBytes {
            replaceResource(id: Self.uniformsResourceId, kind: NvShaderTables.Shader.uniformsResourceKind.value, bytes: uniformBytes)
            lastUniformBytes = uniformBytes
            dirtyResources.append(Self.uniformsResourceId)
        }

        let width = max(120, stageSize.width)
        let height = max(100, stageSize.height)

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
        cachedSceneView = nil
        publishedFrameId = 0
        frameId &+= 1
        if frameId == 0 { frameId = 1 }
    }

    func resourcePayload(id: UInt32) -> (kind: UInt64, slice: NvBufferSlice)? {
        lock.lock()
        defer { lock.unlock() }
        guard let res = pinnedResources[id] else { return nil }
        return (res.kind, NvBufferSlice(ptr: res.ptr.map { UnsafePointer($0) }, len: res.len))
    }

    func publish() -> NvSceneView {
        lock.lock()
        defer { lock.unlock() }

        if let cached = cachedSceneView, publishedFrameId == frameId {
            return cached
        }

        for ptr in pinned { ptr.deallocate() }
        pinned.removeAll()

        tableViews = tables.map { t in
            var dir: [UInt32] = []
            var pages: [UInt32] = []
            if t.sparse {
                dir = [UInt32](repeating: .max, count: (rows.count + Self.pageLen - 1) / Self.pageLen)
                for (r, owner) in t.owners.enumerated() {
                    let idx = NodeId(raw: owner).index
                    if dir[idx / Self.pageLen] == .max {
                        dir[idx / Self.pageLen] = UInt32(pages.count / Self.pageLen)
                        pages.append(contentsOf: repeatElement(0, count: Self.pageLen))
                    }
                    pages[Int(dir[idx / Self.pageLen]) * Self.pageLen + idx % Self.pageLen] = UInt32(r + 1)
                }
            }
            return NvTableView(
                key_lo: t.key.lo,
                key_hi: t.key.hi,
                slot: t.slot,
                words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words),
                dirty_count: 0,
                detached_count: 0,
                row_index_dir_len: UInt32(dir.count),
                row_index_page_count: UInt32(pages.count / Self.pageLen),
                _pad0: 0,
                rows: pin(t.rows),
                owners: pin(t.owners),
                dirty_owners: nil,
                detached_owners: nil,
                row_index_dir: pin(dir),
                row_index_pages: pin(pages)
            )
        }

        facts = SceneFactsTable(nodeCapacity: rows.count) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        let view = NvSceneView(
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            frame_id: frameId,
            node_capacity: UInt32(rows.count),
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: 0,
            children_slab_len: UInt32(children.count),
            table_count: UInt32(tableViews.count),
            scroll_count: 0,
            scene_epoch: 1,
            dirty_resource_count: UInt32(dirtyResources.count),
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: 0,
            overlay_count: 0,
            rows: pin(rows),
            rects: pin(rects),
            text_slab: nil,
            children_slab: pin(children),
            dirty_indices: nil,
            removed_ids: nil,
            tables: pin(tableViews),
            scroll_offsets: nil,
            dirty_resources: pin(dirtyResources),
            moved_indices: nil,
            node_to_paragraph: nil,
            paragraphs: nil,
            paragraph_runs: nil,
            paragraph_text: nil,
            overlays: nil,
            facts: UnsafePointer(facts.entries.baseAddress),
            fact_count: facts.count
        )
        cachedSceneView = view
        publishedFrameId = frameId
        return view
    }

    private func replaceResource(id: UInt32, kind: UInt64, bytes: [UInt8]) {
        if let old = pinnedResources.removeValue(forKey: id) {
            old.ptr?.deallocate()
        }
        guard !bytes.isEmpty else {
            pinnedResources[id] = PinnedResource(kind: kind, ptr: nil, len: 0)
            return
        }
        let ptr = UnsafeMutablePointer<UInt8>.allocate(capacity: bytes.count)
        ptr.initialize(from: bytes, count: bytes.count)
        pinnedResources[id] = PinnedResource(kind: kind, ptr: ptr, len: bytes.count)
    }

    private func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
        guard !values.isEmpty else { return nil }
        let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
        p.initialize(from: values, count: values.count)
        pinned.append(UnsafeMutableRawPointer(p))
        return UnsafePointer(p)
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
            out?.pointee = state.publish()
            return 0
        }
        a.scene_release = { _ in 0 }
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
            guard let handle,
                  let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))),
                  let payload = state.resourcePayload(id: id)
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            kind?.pointee = payload.kind
            out?.pointee = payload.slice
            return 0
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

/// Bridges `ShaderShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvShaderSwiftUIPaintComponent` and `NvShaderMetalRenderer` (real Metal GPU rendering).
@MainActor
public final class ShaderShowcaseSceneBridge: ObservableObject {
    public let renderer: NvShaderMetalRenderer
    public let paintComponent: NvShaderSwiftUIPaintComponent
    public let controller: NvSurfaceController
    private let state: SceneState
    private var lastSize: CGSize = ShaderShowcaseConfig.stageSize

    public init(
        initialConfig: ShaderShowcaseConfig = ShaderShowcaseConfig(),
        renderer: NvShaderMetalRenderer = NvShaderMetalRenderer()
    ) throws {
        let allocated = RuntimeRegistry.shared.allocate()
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
        self.controller.store.sync()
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
    }

    /// Triggers a redraw without resetting the node's monotonic animation clock.
    public func requestAnimationTick() {
        state.bumpFrame()
        controller.store.sync()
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
}
