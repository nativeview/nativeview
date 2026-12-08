import CNvAbi
import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewChartsSwiftUI
import NativeViewHost
import NativeViewSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Per-instance in-memory scene state backing `NvSceneCanvasView` + `NvChartPaintComponent`
/// with real `NvChartsTables.Chart` rows and flat `nv.res.chart_spec` / `nv.res.chart_palette` resources.
internal final class ChartsSceneState: @unchecked Sendable {
    internal static let specResourceId: UInt32 = 1
    internal static let paletteResourceId: UInt32 = 2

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
    private var dirtyResources: [UInt32] = []
    private var resourceEntries: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    private var frameId: UInt64 = 0
    private var generation: UInt32 = 0
    private var publishedSnapshot: PublishedChartsSnapshot?
    private var borrowedSnapshotsByThread: [UInt: [PublishedChartsSnapshot]] = [:]
    private var activeBorrowCount: Int = 0
    private var retiredSnapshots: [PublishedChartsSnapshot] = []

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

    func rebuild(
        specBytes: [UInt8],
        paletteBytes: [UInt8],
        title: String,
        ariaLabel: String,
        selected: NvChartSelection?,
        stageSize: CGSize,
        cornerRadius: Float = 12.0,
        specDirty: Bool = true,
        paletteDirty: Bool = true
    ) -> UInt32 {
        lock.lock()
        defer { lock.unlock() }

        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        textSlab = []
        children = []
        tables = []

        if specBytes.isEmpty {
            resourceEntries.removeValue(forKey: Self.specResourceId)
        } else {
            resourceEntries[Self.specResourceId] = (NvChartsTables.Chart.specResourceKind.value, specBytes)
        }
        if paletteBytes.isEmpty {
            resourceEntries.removeValue(forKey: Self.paletteResourceId)
        } else {
            resourceEntries[Self.paletteResourceId] = (NvChartsTables.Chart.paletteResourceKind.value, paletteBytes)
        }

        dirtyResources = []
        if specDirty { dirtyResources.append(Self.specResourceId) }
        if paletteDirty { dirtyResources.append(Self.paletteResourceId) }

        generation &+= 1
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : ChartsShowcaseConfig.defaultStageSize.width)
        let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : ChartsShowcaseConfig.defaultStageSize.height)
        let bounds = CGRect(x: 0, y: 0, width: width, height: height)

        let root = addNode(parent: .null, rect: bounds)
        let chartNode = addNode(parent: root, rect: bounds)
        setChildren(root, [chartNode])

        let titleSpan = intern(title)
        let ariaSpan = intern(ariaLabel)

        editTable(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults,
            chartNode
        ) { w in
            Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
        }

        editTable(
            NvChartsTables.Chart.key,
            words: NvChartsTables.Chart.words,
            sparse: true,
            defaults: NvChartsTables.Chart.defaults,
            chartNode,
            primary: true
        ) { w in
            Self.put(&w, NvChartsTables.Chart.spec, Self.specResourceId)
            Self.put(&w, NvChartsTables.Chart.palette, Self.paletteResourceId)
            Self.putStr(&w, NvChartsTables.Chart.title, titleSpan)
            Self.putStr(&w, NvChartsTables.Chart.ariaLabel, ariaSpan)
            if let selected {
                Self.put(&w, NvChartsTables.Chart.selectedGroup, UInt32(selected.groupIdx))
                Self.put(&w, NvChartsTables.Chart.selectedItem, UInt32(selected.itemIdx))
            }
        }

        return generation
    }

    func acquireScene() -> NvSceneView {
        let droppedOld: PublishedChartsSnapshot?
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
        let released: PublishedChartsSnapshot
        let retiredToDrop: [PublishedChartsSnapshot]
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

    private func ensurePublishedLocked() -> (snapshot: PublishedChartsSnapshot, droppedOld: PublishedChartsSnapshot?) {
        if let current = publishedSnapshot, current.frameId == frameId {
            return (current, nil)
        }
        var droppedOld: PublishedChartsSnapshot?
        if let old = publishedSnapshot {
            if activeBorrowCount > 0 {
                retiredSnapshots.append(old)
            } else {
                droppedOld = old
            }
        }
        let next = PublishedChartsSnapshot(
            frameId: frameId,
            rows: rows,
            rects: rects,
            textSlab: textSlab,
            children: children,
            tables: tables,
            dirtyResources: dirtyResources,
            resourceEntries: resourceEntries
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

private final class ChartsRuntimeRegistry: @unchecked Sendable {
    static let shared = ChartsRuntimeRegistry()

    private let lock = NSLock()
    private var nextSurfaceId: UInt32 = 300
    private var states: [UInt32: ChartsSceneState] = [:]

    func allocate() -> (surfaceId: UInt32, state: ChartsSceneState) {
        lock.lock()
        defer { lock.unlock() }
        let id = nextSurfaceId
        nextSurfaceId &+= 1
        let state = ChartsSceneState()
        states[id] = state
        return (id, state)
    }

    func state(forSurface surfaceId: UInt32) -> ChartsSceneState? {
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
                ChartsRuntimeRegistry.shared.remove(surfaceId: UInt32(UInt(bitPattern: handle)))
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
                  let state = ChartsRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
            else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            guard let out else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle,
                  let state = ChartsRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle)))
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
            guard let state = ChartsRuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))) else {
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
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4301) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4301) }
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

/// Bridges `ChartsShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvChartPaintComponent`, and exposes the decoded `NvChartModel` for `NvChartView`.
@MainActor
public final class ChartsShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvChartPaintComponent
    @Published public private(set) var metrics: ChartSpecMetrics
    @Published public private(set) var generation: UInt32 = 0
    @Published public private(set) var decodedModel: NvChartModel?
    internal let state: ChartsSceneState
    internal let surfaceId: UInt32
    private var lastSize: CGSize
    private var lastSpecParams: ChartSpecParams
    private var lastSpecBytes: [UInt8]
    private var lastDecodedSpec: NvChartSpecModel?
    private var lastPalettePreset: ChartPalettePreset
    private var lastPaletteBytes: [UInt8]

    public init(
        initialConfig: ChartsShowcaseConfig = ChartsShowcaseConfig(),
        stageSize: CGSize = ChartsShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        let allocated = ChartsRuntimeRegistry.shared.allocate()
        self.surfaceId = allocated.surfaceId
        self.state = allocated.state
        self.lastSize = stageSize
        self.paintComponent = NvChartPaintComponent()

        let encodedSpec = ChartSpecEncoder.encodeSpec(params: initialConfig.specParams)
        let paletteBytes = ChartSpecEncoder.encodePalette(initialConfig.palette.palette)
        self.lastSpecParams = initialConfig.specParams
        self.lastSpecBytes = encodedSpec.bytes
        self.lastDecodedSpec = NvChartSpecModel.decode(bytes: encodedSpec.bytes)
        self.lastPalettePreset = initialConfig.palette
        self.lastPaletteBytes = paletteBytes
        self.metrics = encodedSpec.metrics
        self.decodedModel = self.lastDecodedSpec.map {
            NvChartModel(
                spec: $0,
                palette: initialConfig.palette.palette,
                title: initialConfig.kind.showcaseTitle,
                ariaLabel: initialConfig.kind.showcaseTitle,
                selected: initialConfig.selected
            )
        }
        self.generation = self.state.rebuild(
            specBytes: encodedSpec.bytes,
            paletteBytes: paletteBytes,
            title: initialConfig.kind.showcaseTitle,
            ariaLabel: initialConfig.kind.showcaseTitle,
            selected: initialConfig.selected,
            stageSize: stageSize,
            cornerRadius: cornerRadius,
            specDirty: true,
            paletteDirty: true
        )
        let registry = NvSwiftUIComponentRegistry([paintComponent])
        do {
            self.controller = try NvSurfaceController(
                surfaceId: allocated.surfaceId,
                getInterface: showcaseNoAppInterface,
                runtimeApi: ChartsRuntimeRegistry.runtimeApi,
                components: registry
            )
        } catch {
            ChartsRuntimeRegistry.shared.remove(surfaceId: allocated.surfaceId)
            throw error
        }
        self.controller.store.sync()
    }

    public func update(config: ChartsShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        if let stageSize, stageSize.width > 0, stageSize.height > 0 {
            lastSize = stageSize
        }
        let specChanged = config.specParams != lastSpecParams
        if specChanged {
            let encoded = ChartSpecEncoder.encodeSpec(params: config.specParams)
            lastSpecParams = config.specParams
            lastSpecBytes = encoded.bytes
            lastDecodedSpec = NvChartSpecModel.decode(bytes: encoded.bytes)
            metrics = encoded.metrics
        }
        let paletteChanged = config.palette != lastPalettePreset
        if paletteChanged {
            lastPalettePreset = config.palette
            lastPaletteBytes = ChartSpecEncoder.encodePalette(config.palette.palette)
        }
        decodedModel = lastDecodedSpec.map {
            NvChartModel(
                spec: $0,
                palette: config.palette.palette,
                title: config.kind.showcaseTitle,
                ariaLabel: config.kind.showcaseTitle,
                selected: config.selected
            )
        }
        generation = state.rebuild(
            specBytes: lastSpecBytes,
            paletteBytes: lastPaletteBytes,
            title: config.kind.showcaseTitle,
            ariaLabel: config.kind.showcaseTitle,
            selected: config.selected,
            stageSize: lastSize,
            cornerRadius: cornerRadius,
            specDirty: specChanged,
            paletteDirty: paletteChanged
        )
        controller.store.sync()
    }

    internal func rawResourcePayloadStatusForTesting(id: UInt32) -> Int32 {
        var kind: UInt64 = 0
        var slice = NvBufferSlice(ptr: nil, len: 0)
        return ChartsRuntimeRegistry.runtimeApi.pointee.resource_payload(
            UnsafeMutableRawPointer(bitPattern: max(1, Int(surfaceId))),
            id,
            &kind,
            &slice
        )
    }
}
