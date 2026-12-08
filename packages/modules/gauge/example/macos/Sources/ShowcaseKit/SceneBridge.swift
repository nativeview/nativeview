import CNvAbi
import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewHost
import NativeViewSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Per-instance in-memory scene state backing `NvSceneCanvasView` + `NvGaugePaintComponent`
/// with real `NvGaugeTables.Gauge` rows and ancestor `NvTables.Typography` color inheritance.
internal final class GaugeSceneState: @unchecked Sendable {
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
    private var textSlab: [UInt8] = []
    private var children: [UInt32] = []
    private var tables: [TableBuffer] = []
    private var frameId: UInt64 = 0
    private var generation: UInt32 = 0
    private var publishedSnapshot: PublishedGaugeSnapshot?
    private var borrowedSnapshotsByThread: [UInt: [PublishedGaugeSnapshot]] = [:]
    private var activeBorrowCount: Int = 0
    private var retiredSnapshots: [PublishedGaugeSnapshot] = []

    private static func currentThreadKey() -> UInt {
        UInt(bitPattern: pthread_self())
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

    func rebuild(
        config: GaugeShowcaseConfig,
        stageSize: CGSize,
        cornerRadius: Float = 12.0
    ) -> UInt32 {
        lock.lock()
        defer { lock.unlock() }

        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        textSlab = []
        children = []
        tables = []

        generation &+= 1
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : GaugeShowcaseConfig.defaultStageSize.width)
        let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : GaugeShowcaseConfig.defaultStageSize.height)
        let bounds = CGRect(x: 0, y: 0, width: width, height: height)

        let gaugeRect: CGRect
        if config.style.isCircular {
            let side = max(24.0, min(width - 48.0, height - 32.0))
            gaugeRect = CGRect(
                x: (width - side) * 0.5,
                y: (height - side) * 0.5,
                width: side,
                height: side
            )
        } else {
            let barW = max(32.0, width - 80.0)
            let barH = min(24.0, max(12.0, height * 0.14))
            gaugeRect = CGRect(
                x: (width - barW) * 0.5,
                y: (height - barH) * 0.5,
                width: barW,
                height: barH
            )
        }

        let root = addNode(parent: .null, rect: bounds)
        let gaugeNode = addNode(parent: root, rect: gaugeRect)
        setChildren(root, [gaugeNode])

        let model = config.model
        let labelSpan = intern(model.label)
        let valueTextSpan = intern(model.valueText)

        // Root paints dark stage backdrop + sets ancestor Typography.color for `Inherited` tint and valueText.
        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            root
        ) { w in
            Self.put(&w, NvTables.Visual.background, Rgba.pack(15, 23, 42))
            Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
        }

        editTable(
            NvTables.Typography.key,
            words: NvTables.Typography.words,
            sparse: !NvTables.Typography.dense,
            defaults: NvTables.Typography.defaults,
            root
        ) { w in
            w[0] |= NvTables.Typography.color.explicitMask
            Self.put(&w, NvTables.Typography.color, gaugeInheritedTextColor.packed)
        }

        editTable(
            NvGaugeTables.Gauge.key,
            words: NvGaugeTables.Gauge.words,
            sparse: true,
            defaults: NvGaugeTables.Gauge.defaults,
            gaugeNode,
            primary: true
        ) { w in
            Self.put(&w, NvGaugeTables.Gauge.value, model.value.bitPattern)
            Self.put(&w, NvGaugeTables.Gauge.min, model.min.bitPattern)
            Self.put(&w, NvGaugeTables.Gauge.max, model.max.bitPattern)
            Self.put(&w, NvGaugeTables.Gauge.style, model.style.rawValue)
            Self.putStr(&w, NvGaugeTables.Gauge.label, labelSpan)
            Self.putStr(&w, NvGaugeTables.Gauge.valueText, valueTextSpan)
            if let tint = model.tint {
                Self.put(&w, NvGaugeTables.Gauge.tint, tint.packed)
            }
        }

        return generation
    }

    func acquireScene() -> NvSceneView {
        let droppedOld: PublishedGaugeSnapshot?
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
        let released: PublishedGaugeSnapshot
        let retiredToDrop: [PublishedGaugeSnapshot]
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

    private func ensurePublishedLocked() -> (snapshot: PublishedGaugeSnapshot, droppedOld: PublishedGaugeSnapshot?) {
        if let current = publishedSnapshot, current.frameId == frameId {
            return (current, nil)
        }
        var droppedOld: PublishedGaugeSnapshot?
        if let old = publishedSnapshot {
            if activeBorrowCount > 0 {
                retiredSnapshots.append(old)
            } else {
                droppedOld = old
            }
        }
        let next = PublishedGaugeSnapshot(
            frameId: frameId,
            rows: rows,
            rects: rects,
            textSlab: textSlab,
            children: children,
            tables: tables
        )
        publishedSnapshot = next
        return (next, droppedOld)
    }

    private func intern(_ text: String) -> StrSpan {
        guard !text.isEmpty else { return StrSpan(offset: 0, len: 0) }
        let offset = UInt32(textSlab.count)
        let utf8 = Array(text.utf8)
        textSlab.append(contentsOf: utf8)
        return StrSpan(offset: offset, len: UInt32(utf8.count))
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

    private static func putStr(_ row: inout [UInt32], _ f: FieldSpec, _ span: StrSpan) {
        row[Int(f.word)] = span.offset
        row[Int(f.word) + 1] = span.len
    }
}

private final class GaugeRuntimeRegistry: @unchecked Sendable {
    static let shared = GaugeRuntimeRegistry()

    private let lock = NSLock()
    private var nextSurfaceId: UInt32 = 400
    private var states: [UInt32: GaugeSceneState] = [:]

    func allocate() -> (surfaceId: UInt32, state: GaugeSceneState) {
        lock.lock()
        defer { lock.unlock() }
        let id = nextSurfaceId
        nextSurfaceId &+= 1
        let state = GaugeSceneState()
        states[id] = state
        return (id, state)
    }

    func state(forSurface surfaceId: UInt32) -> GaugeSceneState? {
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
                GaugeRuntimeRegistry.shared.remove(surfaceId: UInt32(UInt(bitPattern: handle)))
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
                  let state = GaugeRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle,
                  let state = GaugeRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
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
        a.resource_payload = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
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
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4401) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4401) }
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

/// Bridges `GaugeShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvGaugePaintComponent`.
@MainActor
public final class GaugeShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvGaugePaintComponent
    @Published public private(set) var generation: UInt32 = 0
    internal let state: GaugeSceneState
    internal let surfaceId: UInt32
    private var lastSize: CGSize

    public init(
        initialConfig: GaugeShowcaseConfig = GaugeShowcaseConfig(),
        stageSize: CGSize = GaugeShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        let allocated = GaugeRuntimeRegistry.shared.allocate()
        self.surfaceId = allocated.surfaceId
        self.state = allocated.state
        self.lastSize = stageSize
        self.paintComponent = NvGaugePaintComponent()
        self.generation = self.state.rebuild(
            config: initialConfig,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        let registry = NvSwiftUIComponentRegistry([paintComponent])
        do {
            self.controller = try NvSurfaceController(
                surfaceId: allocated.surfaceId,
                getInterface: showcaseNoAppInterface,
                runtimeApi: GaugeRuntimeRegistry.runtimeApi,
                components: registry
            )
        } catch {
            GaugeRuntimeRegistry.shared.remove(surfaceId: allocated.surfaceId)
            throw error
        }
        self.controller.store.sync()
    }

    public func update(config: GaugeShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        if let stageSize, stageSize.width > 0, stageSize.height > 0 {
            lastSize = stageSize
        }
        generation = state.rebuild(
            config: config,
            stageSize: lastSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }
}
