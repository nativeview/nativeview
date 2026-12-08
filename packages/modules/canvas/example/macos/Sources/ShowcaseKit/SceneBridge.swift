import CNvAbi
import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewHost
import NativeViewSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Per-instance in-memory scene state backing `NvSceneCanvasView` + `NvCanvasPaintComponent`
/// with real `NvCanvasTables.Canvas` rows and `nv.res.draw_list` flat resources.
internal final class CanvasSceneState: @unchecked Sendable {
    internal static let drawListResourceId: UInt32 = 1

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
    private var resourceEntries: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    private var frameId: UInt64 = 0
    private var generation: UInt32 = 0
    private var publishedSnapshot: PublishedCanvasSnapshot?
    private var borrowedSnapshotsByThread: [UInt: [PublishedCanvasSnapshot]] = [:]
    private var activeBorrowCount: Int = 0
    private var retiredSnapshots: [PublishedCanvasSnapshot] = []

    private static func currentThreadKey() -> UInt {
        UInt(bitPattern: pthread_self())
    }

    internal enum ResourceLookupResult {
        case notBorrowed
        case notFound
        case found(kind: UInt64, bytes: UnsafePointer<UInt8>?, len: Int)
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

    func rebuild(drawListBytes: [UInt8], stageSize: CGSize, cornerRadius: Float = 12.0) -> UInt32 {
        lock.lock()
        defer { lock.unlock() }

        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        tables = []
        if drawListBytes.isEmpty {
            resourceEntries.removeValue(forKey: Self.drawListResourceId)
        } else {
            resourceEntries[Self.drawListResourceId] = (NvDrawList.kind.value, drawListBytes)
        }
        dirtyResources = [Self.drawListResourceId]
        generation &+= 1
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : CanvasShowcaseConfig.defaultStageSize.width)
        let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : CanvasShowcaseConfig.defaultStageSize.height)
        let bounds = CGRect(x: 0, y: 0, width: width, height: height)

        let root = addNode(parent: .null, rect: bounds)
        let canvasNode = addNode(parent: root, rect: bounds)
        setChildren(root, [canvasNode])

        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            canvasNode
        ) { w in
            Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
        }
        editTable(
            NvCanvasTables.Canvas.key,
            words: NvCanvasTables.Canvas.words,
            sparse: true,
            defaults: NvCanvasTables.Canvas.defaults,
            canvasNode,
            primary: true
        ) { w in
            Self.put(&w, NvCanvasTables.Canvas.drawList, Self.drawListResourceId)
            Self.put(&w, NvCanvasTables.Canvas.generation, generation)
        }

        return generation
    }

    func acquireScene() -> NvSceneView {
        let droppedOld: PublishedCanvasSnapshot?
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
        let released: PublishedCanvasSnapshot
        let retiredToDrop: [PublishedCanvasSnapshot]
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
        lock.unlock()
        withExtendedLifetime((released, retiredToDrop)) {}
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
        return .found(kind: payload.kind, bytes: payload.bytes, len: payload.len)
    }

    private func ensurePublishedLocked() -> (snapshot: PublishedCanvasSnapshot, droppedOld: PublishedCanvasSnapshot?) {
        if let current = publishedSnapshot, current.frameId == frameId {
            return (current, nil)
        }
        var droppedOld: PublishedCanvasSnapshot?
        if let old = publishedSnapshot {
            if activeBorrowCount > 0 {
                retiredSnapshots.append(old)
            } else {
                droppedOld = old
            }
        }
        let next = PublishedCanvasSnapshot(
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
                tables[ti].rows.replaceSubrange(existing * words ..< (existing + 1) * words, with: row)
            } else {
                tables[ti].owners.append(id.raw)
                tables[ti].rows.append(contentsOf: row)
            }
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need {
                tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count))
            }
            tables[ti].rows.replaceSubrange(id.index * words ..< (id.index + 1) * words, with: row)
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

private final class CanvasRuntimeRegistry: @unchecked Sendable {
    static let shared = CanvasRuntimeRegistry()

    private let lock = NSLock()
    private var nextSurfaceId: UInt32 = 200
    private var states: [UInt32: CanvasSceneState] = [:]

    func allocate() -> (surfaceId: UInt32, state: CanvasSceneState) {
        lock.lock()
        defer { lock.unlock() }
        let id = nextSurfaceId
        nextSurfaceId &+= 1
        let state = CanvasSceneState()
        states[id] = state
        return (id, state)
    }

    func state(forSurface surfaceId: UInt32) -> CanvasSceneState? {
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
                CanvasRuntimeRegistry.shared.remove(surfaceId: UInt32(UInt(bitPattern: handle)))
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
                  let state = CanvasRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle,
                  let state = CanvasRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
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
            guard let state = CanvasRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))) else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            switch state.resourcePayload(id: id) {
            case .notBorrowed:
                return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            case .notFound:
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            case .found(let resKind, let bytes, let len):
                kind?.pointee = resKind
                out.pointee = NvBufferSlice(ptr: bytes, len: len)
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
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4201) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4201) }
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

/// Bridges `CanvasShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvCanvasPaintComponent`, rendering `nv.res.draw_list` payloads through `NativeViewCanvasAppleCore`.
@MainActor
public final class CanvasShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvCanvasPaintComponent
    @Published public private(set) var metrics: DrawListMetrics
    @Published public private(set) var generation: UInt32 = 0
    internal let state: CanvasSceneState
    internal let surfaceId: UInt32
    private var lastSize: CGSize = CanvasShowcaseConfig.defaultStageSize

    public init(
        initialConfig: CanvasShowcaseConfig = CanvasShowcaseConfig(),
        stageSize: CGSize = CanvasShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        let allocated = CanvasRuntimeRegistry.shared.allocate()
        self.surfaceId = allocated.surfaceId
        self.state = allocated.state
        self.lastSize = stageSize
        self.paintComponent = NvCanvasPaintComponent()
        let encoded = CanvasSceneBuilder.encode(config: initialConfig, size: stageSize)
        self.metrics = encoded.metrics
        self.generation = self.state.rebuild(
            drawListBytes: encoded.bytes,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        let registry = NvSwiftUIComponentRegistry([paintComponent])
        do {
            self.controller = try NvSurfaceController(
                surfaceId: allocated.surfaceId,
                getInterface: showcaseNoAppInterface,
                runtimeApi: CanvasRuntimeRegistry.runtimeApi,
                components: registry
            )
        } catch {
            CanvasRuntimeRegistry.shared.remove(surfaceId: allocated.surfaceId)
            throw error
        }
        self.controller.store.sync()
    }

    public func update(config: CanvasShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        if let stageSize, stageSize.width > 0, stageSize.height > 0 {
            lastSize = stageSize
        }
        let encoded = CanvasSceneBuilder.encode(config: config, size: lastSize)
        metrics = encoded.metrics
        generation = state.rebuild(
            drawListBytes: encoded.bytes,
            stageSize: lastSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }

    /// Publishes an explicit raw `nv.res.draw_list` payload (e.g. canonical 96x96 parity test).
    public func publishRaw(
        bytes: [UInt8],
        metrics: DrawListMetrics,
        stageSize: CGSize,
        cornerRadius: Float = 0.0
    ) {
        lastSize = stageSize
        self.metrics = metrics
        generation = state.rebuild(
            drawListBytes: bytes,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }

    internal static var runtimeApiForTesting: NvRuntimeApi {
        CanvasRuntimeRegistry.runtimeApi.pointee
    }

    internal func rawResourcePayloadStatusForTesting(id: UInt32) -> Int32 {
        var kind: UInt64 = 0
        var slice = NvBufferSlice(ptr: nil, len: 0)
        return CanvasRuntimeRegistry.runtimeApi.pointee.resource_payload(
            UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId))),
            id,
            &kind,
            &slice
        )
    }

    internal func rawResourcePayloadNullOutStatusForTesting(id: UInt32) -> Int32 {
        var kind: UInt64 = 0
        return CanvasRuntimeRegistry.runtimeApi.pointee.resource_payload(
            UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId))),
            id,
            &kind,
            nil
        )
    }
}
