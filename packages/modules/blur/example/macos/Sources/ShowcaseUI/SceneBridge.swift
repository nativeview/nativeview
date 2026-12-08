import CNvAbi
import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurSwiftUI
import NativeViewHost
import NativeViewSwiftUI

private func showcaseNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Immutable published `NvSceneView` snapshot owning all pinned slab allocations and
/// `SceneFactsTable` storage until every overlapping `scene_acquire` borrow releases.
private final class PublishedBlurSnapshot: @unchecked Sendable {
    let view: NvSceneView
    let frameId: UInt64
    private let facts: SceneFactsTable<NvSceneFact>
    private let pinned: [UnsafeMutableRawPointer]

    init(
        view: NvSceneView,
        frameId: UInt64,
        facts: SceneFactsTable<NvSceneFact>,
        pinned: [UnsafeMutableRawPointer]
    ) {
        self.view = view
        self.frameId = frameId
        self.facts = facts
        self.pinned = pinned
    }

    deinit {
        for ptr in pinned { ptr.deallocate() }
    }
}

/// Per-instance in-memory scene state backing `NvSceneCanvasView` + `NvBlurOverlayComponent`
/// without requiring an external `libnv_runtime` dynamic library.
private final class SceneState: @unchecked Sendable {
    private static let pageLen = Int(nvRowIndexPageLen)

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
    private var textSlab: [UInt8] = []
    private var tables: [TableBuffer] = []
    private var frameId: UInt64 = 0
    private var activeSnapshot: PublishedBlurSnapshot?
    private var retiredSnapshots: [PublishedBlurSnapshot] = []
    private var activeBorrows: Int = 0

    func rebuild(config: BlurShowcaseConfig, stageSize: CGSize) {
        var toDrop: [PublishedBlurSnapshot] = []
        lock.lock()
        if let prev = activeSnapshot {
            if activeBorrows > 0 {
                retiredSnapshots.append(prev)
            } else {
                toDrop.append(prev)
            }
            activeSnapshot = nil
        }
        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        textSlab = []
        tables = []
        frameId &+= 1
        if frameId == 0 { frameId = 1 }

        let width = max(240, stageSize.width)
        let height = max(200, stageSize.height)
        let sx = width / ShowcaseBackdrop.stageSize.width
        let sy = height / ShowcaseBackdrop.stageSize.height

        let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
        editVisual(root) { w in
            Self.put(&w, NvTables.Visual.background, ShowcaseBackdrop.stageBackgroundRgba)
            Self.put(&w, NvTables.Visual.overflowX, UInt32(NV_OVERFLOW_HIDDEN))
            Self.put(&w, NvTables.Visual.overflowY, UInt32(NV_OVERFLOW_HIDDEN))
        }

        var rootChildren: [NodeId] = []
        for shape in ShowcaseBackdrop.shapes {
            let scaled = CGRect(
                x: shape.frame.minX * sx,
                y: shape.frame.minY * sy,
                width: shape.frame.width * sx,
                height: shape.frame.height * sy
            )
            let node = addNode(parent: root, rect: scaled)
            let scaledRadius = Float(shape.radius * min(sx, sy))
            editVisual(node) { w in
                Self.put(&w, NvTables.Visual.background, shape.color)
                Self.put(&w, NvTables.Visual.borderRadius, scaledRadius.bitPattern)
            }
            rootChildren.append(node)
        }

        let cardW = width < 460 ? min(max(220, width - 24), 340) : min(max(260, width * 0.62), 420)
        let cardH = min(max(148, height * 0.74), 184)
        let cardRect = CGRect(
            x: (width - cardW) * 0.5,
            y: (height - cardH) * 0.5,
            width: cardW,
            height: cardH
        )
        let blurNode = addNode(parent: root, rect: cardRect)
        let props = config.sanitizedProps
        editVisual(blurNode) { w in
            Self.put(&w, NvTables.Visual.borderRadius, Float(config.clampedCornerRadius(in: cardRect.size)).bitPattern)
            Self.put(&w, NvTables.Visual.cornerCurve, config.cornerCurve.wireValue.rawValue)
            Self.put(&w, NvTables.Visual.borderWidth, Float(1.25).bitPattern)
            Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(255, 255, 255, 110))
        }
        editTable(
            NvBlurTables.BlurSurface.key,
            words: NvBlurTables.BlurSurface.words,
            sparse: true,
            defaults: NvBlurTables.BlurSurface.defaults,
            blurNode,
            primary: true
        ) { w in
            Self.put(&w, NvBlurTables.BlurSurface.material, props.material.rawValue)
            Self.put(&w, NvBlurTables.BlurSurface.intensity, props.intensity.bitPattern)
            if let tint = props.tint {
                Self.put(&w, NvBlurTables.BlurSurface.tint, tint.packed)
            } else {
                let f = NvBlurTables.BlurSurface.tint
                w[Int(f.word)] &= ~(UInt32(1) << f.shift)
                w[Int(f.valWord)] = 0
            }
        }

        let titleText = "\(ShowcaseMaterials.label(for: props.material)) Material"
        let pct = Int((props.intensity * 100.0).rounded())
        let pxStr = String(format: "%.1f", config.effectiveBlurPx)
        let readoutText = "Blur ~\(pxStr)px  •  Intensity \(pct)%  •  Tint: \(config.tint.label)  •  \(config.cornerCurve.label)"
        #if canImport(AppKit)
        let noteText = "Foreground typography renders crisp above NSVisualEffectView."
        #elseif canImport(UIKit)
        let noteText = "Foreground typography renders crisp above UIVisualEffectView."
        #else
        let noteText = "Foreground typography renders crisp above native blur."
        #endif

        let titleNode = addTextNode(
            parent: blurNode,
            rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 18, width: cardW - 40, height: 28),
            text: titleText,
            fontSize: 18,
            weight: 600,
            color: Rgba.pack(248, 250, 252, 255)
        )
        let readoutNode = addTextNode(
            parent: blurNode,
            rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 52, width: cardW - 40, height: 44),
            text: readoutText,
            fontSize: 12.5,
            weight: 500,
            color: Rgba.pack(226, 232, 240, 240)
        )
        let noteNode = addTextNode(
            parent: blurNode,
            rect: CGRect(x: cardRect.minX + 20, y: cardRect.minY + 102, width: cardW - 40, height: 42),
            text: noteText,
            fontSize: 12,
            weight: 400,
            color: Rgba.pack(241, 245, 249, 220)
        )
        setChildren(blurNode, [titleNode, readoutNode, noteNode])

        rootChildren.append(blurNode)
        setChildren(root, rootChildren)
        lock.unlock()
        withExtendedLifetime(toDrop) {}
    }

    func acquireScene() -> NvSceneView {
        var toDrop: [PublishedBlurSnapshot] = []
        lock.lock()
        if let existing = activeSnapshot, existing.frameId == frameId {
            activeBorrows += 1
            let view = existing.view
            lock.unlock()
            return view
        }

        var pinned: [UnsafeMutableRawPointer] = []
        let tableViews: [NvTableView] = tables.map { t in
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
                rows: Self.pin(t.rows, into: &pinned),
                owners: Self.pin(t.owners, into: &pinned),
                dirty_owners: nil,
                detached_owners: nil,
                row_index_dir: Self.pin(dir, into: &pinned),
                row_index_pages: Self.pin(pages, into: &pinned)
            )
        }

        let facts = SceneFactsTable(nodeCapacity: rows.count) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        let view = NvSceneView(
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            frame_id: frameId,
            node_capacity: UInt32(rows.count),
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: UInt32(textSlab.count),
            children_slab_len: UInt32(children.count),
            table_count: UInt32(tableViews.count),
            scroll_count: 0,
            scene_epoch: 1,
            dirty_resource_count: 0,
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: 0,
            overlay_count: 0,
            rows: Self.pin(rows, into: &pinned),
            rects: Self.pin(rects, into: &pinned),
            text_slab: Self.pin(textSlab, into: &pinned),
            children_slab: Self.pin(children, into: &pinned),
            dirty_indices: nil,
            removed_ids: nil,
            tables: Self.pin(tableViews, into: &pinned),
            scroll_offsets: nil,
            dirty_resources: nil,
            moved_indices: nil,
            node_to_paragraph: nil,
            paragraphs: nil,
            paragraph_runs: nil,
            paragraph_text: nil,
            overlays: nil,
            facts: UnsafePointer(facts.entries.baseAddress),
            fact_count: facts.count
        )
        let snapshot = PublishedBlurSnapshot(
            view: view,
            frameId: frameId,
            facts: facts,
            pinned: pinned
        )
        if let prev = activeSnapshot {
            if activeBorrows > 0 {
                retiredSnapshots.append(prev)
            } else {
                toDrop.append(prev)
            }
        }
        activeSnapshot = snapshot
        activeBorrows += 1
        lock.unlock()
        withExtendedLifetime(toDrop) {}
        return view
    }

    func releaseScene() -> Int32 {
        var toDrop: [PublishedBlurSnapshot] = []
        lock.lock()
        guard activeBorrows > 0 else {
            lock.unlock()
            return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        }
        activeBorrows -= 1
        if activeBorrows == 0 && !retiredSnapshots.isEmpty {
            toDrop = retiredSnapshots
            retiredSnapshots.removeAll()
        }
        lock.unlock()
        withExtendedLifetime(toDrop) {}
        return 0
    }

    var activeBorrowCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return activeBorrows
    }

    var retiredSnapshotCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return retiredSnapshots.count
    }

    private static func pin<T>(_ values: [T], into pinned: inout [UnsafeMutableRawPointer]) -> UnsafePointer<T>? {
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

    private func addTextNode(
        parent: NodeId,
        rect: CGRect,
        text: String,
        fontSize: Float,
        weight: UInt32,
        color: UInt32
    ) -> NodeId {
        let node = addNode(parent: parent, rect: rect)
        let off = UInt32(textSlab.count)
        let bytes = Array(text.utf8)
        textSlab.append(contentsOf: bytes)
        editTable(
            NvTables.Text.key,
            words: NvTables.Text.words,
            sparse: !NvTables.Text.dense,
            defaults: NvTables.Text.defaults,
            node
        ) { w in
            w[Int(NvTables.Text.text.word)] = off
            w[Int(NvTables.Text.text.word) + 1] = UInt32(bytes.count)
        }
        editTable(
            NvTables.Typography.key,
            words: NvTables.Typography.words,
            sparse: !NvTables.Typography.dense,
            defaults: NvTables.Typography.defaults,
            node
        ) { w in
            Self.put(&w, NvTables.Typography.fontSize, fontSize.bitPattern)
            Self.put(&w, NvTables.Typography.fontWeight, weight)
            Self.put(&w, NvTables.Typography.color, color)
            var explicitMask: UInt32 = 0
            for f in [NvTables.Typography.fontSize, NvTables.Typography.fontWeight, NvTables.Typography.color] {
                explicitMask |= UInt32(1) << UInt32(f.explicitBit)
            }
            w[0] |= explicitMask
        }
        return node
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
    private var nextSurfaceId: UInt32 = 100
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
            guard let handle, let out else {
                return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            }
            guard let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))) else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            out.pointee = state.acquireScene()
            return 0
        }
        a.scene_release = { handle in
            guard let handle else {
                return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
            }
            guard let state = RuntimeRegistry.shared.state(forSurface: UInt32(UInt(bitPattern: handle))) else {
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

/// Bridges `BlurShowcaseConfig` updates directly into a live `NvSurfaceController` registered with
/// `NvBlurOverlayComponent`, so `NvSceneCanvasView` mounts real `NSVisualEffectView` (macOS) or
/// `UIVisualEffectView` (iOS) surfaces.
@MainActor
public final class BlurShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let overlayComponent: NvBlurOverlayComponent
    private let state: SceneState
    private var lastSize: CGSize = ShowcaseBackdrop.stageSize

    public init(initialConfig: BlurShowcaseConfig = BlurShowcaseConfig()) throws {
        let allocated = RuntimeRegistry.shared.allocate()
        self.state = allocated.state
        self.overlayComponent = NvBlurOverlayComponent()
        self.state.rebuild(config: initialConfig, stageSize: ShowcaseBackdrop.stageSize)
        let registry = NvSwiftUIComponentRegistry(overlays: [overlayComponent])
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

    public func update(config: BlurShowcaseConfig, stageSize: CGSize? = nil) {
        if let stageSize, stageSize.width > 0, stageSize.height > 0 {
            lastSize = stageSize
        }
        state.rebuild(config: config, stageSize: lastSize)
        controller.store.sync()
    }

    /// Current live `NvBlurSurfaceDescriptor` emitted by `NvBlurOverlayComponent`.
    public var currentDescriptor: NvBlurSurfaceDescriptor? {
        controller.store.blurSurfaces().first
    }

    public var activeBorrowCountForTesting: Int { state.activeBorrowCountForTesting }
    public var retiredSnapshotCountForTesting: Int { state.retiredSnapshotCountForTesting }
}
