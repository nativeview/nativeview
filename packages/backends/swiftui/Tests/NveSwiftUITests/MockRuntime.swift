import CNveAbi
import Foundation
import NveHost
import NveHostAbi
@testable import NveSwiftUI

private let pageLen = Int(nveRowIndexPageLen)

/// Builds a published runtime scene in Swift memory: node rows / rects / slabs plus word-table
/// rows written through the generated `NveTables` field specs.
struct SceneBuilder {
    struct Table {
        let key: Key64
        let slot: UInt32
        let words: Int
        let sparse: Bool
        var rows: [UInt32] = []
        var owners: [UInt32] = []
    }

    var rows: [NveNodeRow] = [NveNodeRow()]
    var rects: [NveLayoutRect] = [NveLayoutRect()]
    var text: [UInt8] = []
    var children: [UInt32] = []
    var tables: [Table] = []
    var nodeToParagraph: [UInt32] = [UInt32.max]
    var paragraphs: [NveParagraphSpan] = []
    var paragraphRuns: [NveTextRun] = []
    var paragraphText: [UInt8] = []
    var overlays: [NveOverlayItem] = []
    /// The `box_kinds` scene fact by node slot (`NVE_BOX_KIND_BOX` when absent): the runtime's
    /// effective display, which hosts read instead of the raw `nve.layout.display` row.
    var boxKinds: [Int: UInt8] = [:]

    mutating func boxKind(_ id: NodeId, _ kind: UInt32) {
        boxKinds[id.index] = UInt8(kind)
    }

    /// Raw ids the `focusable` scene fact marks (the runtime computes it; fixtures declare it).
    var focusable: Set<UInt32> = []

    mutating func addOverlay(
        _ id: NodeId, rect: CGRect, flags: UInt16 = 0, layer: UInt8 = 1, anchor: NodeId = .null,
        backdropColor: UInt32 = 0x8C2A_170F
    ) {
        overlays.append(NveOverlayItem(
            node_id: id.raw,
            x: Float(rect.minX), y: Float(rect.minY),
            width: Float(rect.width), height: Float(rect.height),
            flags: flags, layer: layer, _pad: 0, backdrop_color: backdropColor, anchor_node_id: anchor.raw
        ))
    }

    /// The `top_layer_states` scene fact like the runtime publishes: every overlay item's slot hoisted.
    func topLayerStates() -> [UInt8] {
        var states = [UInt8](repeating: UInt8(NVE_TOP_LAYER_STATE_NONE), count: rows.count)
        for ov in overlays { states[NodeId(raw: ov.node_id).index] = UInt8(NVE_TOP_LAYER_STATE_HOISTED) }
        return states
    }

    /// The `topmost_modal` / `close_target` facts like the runtime publishes them
    /// (`LaidOutScene::close_request_target`): front to back, the first modal or `CLOSE_ON_ESCAPE`
    /// overlay owns the close request and closes only with `CLOSE_ON_ESCAPE`.
    func topLayerFacts() -> (topmostModal: UInt32, closeTarget: UInt32) {
        let isModal = { (ov: NveOverlayItem) in UInt32(ov.flags) & UInt32(NVE_OVERLAY_FLAG_MODAL) != 0 }
        let escapes = { (ov: NveOverlayItem) in UInt32(ov.flags) & UInt32(NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0 }
        let owner = overlays.last { isModal($0) || escapes($0) }
        return (overlays.last(where: isModal)?.node_id ?? 0, owner.flatMap { escapes($0) ? $0.node_id : nil } ?? 0)
    }

    /// Adds a live node at the next slot and returns its id.
    @discardableResult
    mutating func node(parent: NodeId = .null, rect: CGRect = .zero, generation: UInt8 = 0) -> NodeId {
        var row = NveNodeRow()
        row.parent = parent.raw
        row.generation = generation
        row.primary_slot = 0xFF
        row.flags = 1
        rows.append(row)
        rects.append(NveLayoutRect(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height)))
        nodeToParagraph.append(UInt32.max)
        return NodeId(index: UInt32(rows.count - 1), generation: generation)
    }

    mutating func setParagraph(
        _ id: NodeId,
        text str: String,
        runs: [NveTextRun],
        align: UInt8 = UInt8(NVE_TEXT_ALIGN_START),
        baseDirection: UInt8 = UInt8(NVE_BASE_DIR_AUTO),
        maxLines: UInt32 = 0
    ) {
        let pIdx = UInt32(paragraphs.count)
        let textOff = UInt32(paragraphText.count)
        let utf8 = Array(str.utf8)
        paragraphText.append(contentsOf: utf8)
        let runOff = UInt32(paragraphRuns.count)
        paragraphRuns.append(contentsOf: runs)
        var span = NveParagraphSpan()
        span.owner_node_id = id.raw
        span.text_off = textOff
        span.text_len = UInt32(utf8.count)
        span.run_off = runOff
        span.run_len = UInt32(runs.count)
        span.text_align = align
        span.base_direction = baseDirection
        span.max_lines = maxLines
        paragraphs.append(span)
        nodeToParagraph[id.index] = pIdx
    }

    mutating func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    mutating func str(_ s: String) -> (UInt32, UInt32) {
        let off = UInt32(text.count)
        text.append(contentsOf: Array(s.utf8))
        return (off, UInt32(s.utf8.count))
    }

    /// Row words for `id` in table `key` (created dense-or-sparse on first use, filled with defaults).
    mutating func edit(_ key: Key64, words: Int, sparse: Bool, defaults: [UInt32], _ id: NodeId, primary: Bool = false, _ body: (inout [UInt32]) -> Void) {
        let t: Int
        if let found = tables.firstIndex(where: { $0.key == key }) {
            t = found
        } else {
            tables.append(Table(key: key, slot: UInt32(tables.count), words: words, sparse: sparse))
            t = tables.count - 1
        }
        let slot = tables[t].slot
        let w = slot >> 5
        let bit = UInt32(1) << (slot & 31)
        switch w {
        case 0: rows[id.index].table_set.0 |= bit
        case 1: rows[id.index].table_set.1 |= bit
        case 2: rows[id.index].table_set.2 |= bit
        default: rows[id.index].table_set.3 |= bit
        }
        if primary && slot < 128 {
            rows[id.index].primary_slot = UInt8(slot)
        }
        var row = defaults
        body(&row)
        if sparse {
            tables[t].owners.append(id.raw)
            tables[t].rows.append(contentsOf: row)
        } else {
            // Like the runtime: unattached dense rows are zero, not defaults.
            let need = (id.index + 1) * words
            if tables[t].rows.count < need {
                tables[t].rows.append(contentsOf: repeatElement(0, count: need - tables[t].rows.count))
            }
            tables[t].rows.replaceSubrange(id.index * words..<(id.index + 1) * words, with: row)
        }
    }

    /// The store's paged node-index -> `row + 1` index over sparse `owners` (the last row of an
    /// owner wins, as an edit replaces it): `(row_index_dir, row_index_pages)`.
    func rowIndex(_ table: Table) -> ([UInt32], [UInt32]) {
        guard table.sparse else { return ([], []) }
        var dir = [UInt32](repeating: .max, count: (rows.count + pageLen - 1) / pageLen)
        var pages: [UInt32] = []
        for (r, owner) in table.owners.enumerated() {
            let index = NodeId(raw: owner).index
            if dir[index / pageLen] == .max {
                dir[index / pageLen] = UInt32(pages.count / pageLen)
                pages.append(contentsOf: repeatElement(0, count: pageLen))
            }
            pages[Int(dir[index / pageLen]) * pageLen + index % pageLen] = UInt32(r + 1)
        }
        return (dir, pages)
    }

    static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
        let mask: UInt32 = f.bits >= 32 ? .max : ((1 << UInt32(f.bits)) - 1) << UInt32(f.shift)
        let encoded: UInt32
        switch f.opt {
        case .required, .zeroNiche:
            encoded = v
        case .plusOne:
            encoded = v &+ 1
        case .bit0Present:
            encoded = (v << 1) | 1
        case .tagXor:
            encoded = v ^ (f.kind == .length ? 0b11 : 0xC000)
        case .wideBit:
            row[Int(f.valWord)] = v
            encoded = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((encoded << UInt32(f.shift)) & mask)
    }

    static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: Float) { put(&row, f, v.bitPattern) }

    static func setExplicit(_ row: inout [UInt32], _ fields: FieldSpec...) {
        for f in fields { row[0] |= f.explicitMask }
    }

    static func setEvents(_ row: inout [UInt32], eventsWord: UInt8, _ bits: UInt32) {
        row[Int(eventsWord)] = bits
    }

    static func put(_ row: inout [UInt32], _ f: FieldSpec, _ span: (UInt32, UInt32)) {
        row[Int(f.word)] = span.0
        row[Int(f.word) + 1] = span.1
    }

    static func rgba(_ r: UInt32, _ g: UInt32, _ b: UInt32, _ a: UInt32 = 255) -> UInt32 { r | g << 8 | b << 16 | a << 24 }

    mutating func visual(_ id: NodeId, _ body: (inout [UInt32]) -> Void) {
        edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, id, body)
    }

    mutating func text(_ id: NodeId, _ s: String) {
        let span = str(s)
        edit(NveTables.Text.key, words: NveTables.Text.words, sparse: true, defaults: NveTables.Text.defaults, id) {
            Self.put(&$0, NveTables.Text.text, span)
        }
    }

    mutating func typography(_ id: NodeId, _ body: (inout [UInt32]) -> Void) {
        edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, id, body)
    }

    mutating func sparse(_ key: Key64, words: Int, defaults: [UInt32], _ id: NodeId, primary: Bool = false, _ body: (inout [UInt32]) -> Void = { _ in }) {
        edit(key, words: words, sparse: true, defaults: defaults, id, primary: primary, body)
    }
}

/// Recording `NveRuntimeApi` double serving a `SceneBuilder` scene (single global instance: C
/// function pointers cannot capture).
final class MockRuntime: @unchecked Sendable {
    static let shared = MockRuntime()
    static let handle = UnsafeMutableRawPointer(bitPattern: 0x1000)!
    static let moduleHandle = UnsafeMutableRawPointer(bitPattern: 0x2000)!

    var scene = SceneBuilder()
    var scenesBySurface: [UInt32: SceneBuilder] = [:]
    var frameId: UInt64 = 1
    var removed: [UInt32] = []
    var dirty: [UInt32] = []
    var schema = NVE_RUNTIME_SCHEMA_HASH
    var tickChanged = true
    var failNextWith: Int32?
    var lastError = ""
    var hitResult: UInt32 = 0
    /// Status `hit_test_painted` returns (`0`: OK).
    var paintedHitStatus: Int32 = 0
    var scroll: [UInt32: (Float, Float)] = [:]
    var resources: [UInt32: [UInt8]] = [:]
    var resourceKinds: [UInt32: UInt64] = [:]
    var sceneEpoch: UInt32 = 0
    var dirtyResources: [UInt32] = []
    var state: [UInt8] = []
    var emitted = EventBatchBuilder()

    var creates = 0, destroys = 0, acquires = 0, releases = 0, ticks = 0, attaches = 0, detaches = 0
    /// `load_app_module` calls: path and `carry_state`.
    var loads: [(String, UInt32)] = []
    var propCounts: [UInt32] = []
    var dispatched: [[NveSwiftUI.NveEvent]] = []
    var viewports: [(Float, Float, Float)] = []
    var pairedUri = ""
    var paired = false
    var restored: [UInt8] = []
    var patches: [Int] = []
    var wake: (NveRuntimeWakeFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var intrinsicSize: (NveRuntimeIntrinsicSizeInvalidatedFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var measurer: (NveRuntimeMeasureParagraphFn?, NveRuntimeHitTestParagraphFn?, UnsafeMutableRawPointer?) = (nil, nil, nil)
    var measuredConstraints: [(NveSizeConstraints, UInt32)] = []
    var frame0Saves: [(String, UInt64, UInt64)] = []
    var frame0FileBoots: [(String, UInt64, UInt64)] = []
    var frame0BytesBoots: [(Int, UInt64, UInt64)] = []
    var frame0DefaultStatus: Int32 = Int32(NVE_RUNTIME_NOT_FOUND.rawValue)
    var hostCallbackSets: [Bool] = []
    var completedRequests: [(UInt64, Int32, [UInt8])] = []
    var pushedEvents: [(UInt32, UInt32, [UInt8])] = []
    var publishedChannels: [(UInt32, UInt32, [UInt8])] = []
    var intrinsicInvalidated: (NveRuntimeIntrinsicSizeInvalidatedFn?, UnsafeMutableRawPointer?) = (nil, nil)
    var intrinsicInvalidatedSetCount = 0
    var intrinsicInvalidatedClearCount = 0
    var measureCalls: [(constraints: NveSizeConstraints, flags: UInt32)] = []
    var measureHandler: ((NveSizeConstraints, UInt32) -> NveSurfaceMeasure)?
    var failCallbackClearWith: Int32?
    var onDispatchEvents: (([NveSwiftUI.NveEvent]) -> Void)?
    var resourcePayloadCalls = 0
    var registeredInterfaces: [UInt32] = []
    var unregisteredInterfaces: [UInt32] = []

    private var pinned: [UnsafeMutableRawPointer] = []
    private var view = NveSceneView()
    /// Scene facts of `view` (kept alive with it).
    private var facts = SceneFactsTable<NveSceneFact>(nodeCapacity: 0) { NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3) }
    private var tableViews: [NveTableView] = []

    func reset() {
        let fresh = MockRuntime()
        scene = fresh.scene
        scenesBySurface = [:]
        frameId = 1; removed = []; dirty = []; schema = NVE_RUNTIME_SCHEMA_HASH; tickChanged = true
        failNextWith = nil; lastError = ""; hitResult = 0; paintedHitStatus = 0; scroll = [:]; resources = [:]; resourceKinds = [:]; sceneEpoch = 0; dirtyResources = []
        state = []; emitted = EventBatchBuilder()
        creates = 0; destroys = 0; acquires = 0; releases = 0; ticks = 0; attaches = 0; detaches = 0; loads = []
        propCounts = []; dispatched = []; viewports = []; pairedUri = ""; paired = false; restored = []; patches = []
        wake = (nil, nil); intrinsicSize = (nil, nil); measurer = (nil, nil, nil)
        measuredConstraints = []; frame0Saves = []; frame0FileBoots = []; frame0BytesBoots = []
        frame0DefaultStatus = Int32(NVE_RUNTIME_NOT_FOUND.rawValue)
        hostCallbackSets = []; completedRequests = []; pushedEvents = []; publishedChannels = []
        intrinsicInvalidated = (nil, nil); intrinsicInvalidatedSetCount = 0; intrinsicInvalidatedClearCount = 0
        measureCalls = []; measureHandler = nil
        failCallbackClearWith = nil; onDispatchEvents = nil; resourcePayloadCalls = 0
        registeredInterfaces = []; unregisteredInterfaces = []
    }

    fileprivate func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
        guard !values.isEmpty else { return nil }
        let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
        p.initialize(from: values, count: values.count)
        pinned.append(UnsafeMutableRawPointer(p))
        return UnsafePointer(p)
    }

    fileprivate func publish(_ target: SceneBuilder? = nil) -> NveSceneView {
        let active = target ?? scene
        tableViews = active.tables.map { t in
            let (dir, pages) = active.rowIndex(t)
            return NveTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages))
        }
        // Like the runtime: every scroll container's offset, sorted by node id.
        let scrollOffsets = scroll.keys.sorted().map { NveScrollOffset(node_id: $0, x: scroll[$0]!.0, y: scroll[$0]!.1) }
        facts = SceneFactsTable(nodeCapacity: active.rows.count) { NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3) }
        for (slot, state) in active.topLayerStates().enumerated() { facts.topLayerStates[slot] = state }
        for (slot, kind) in active.boxKinds { facts.boxKinds[slot] = kind }
        (facts.topmostModal, facts.closeTarget) = active.topLayerFacts()
        for id in active.focusable { facts.focusable[NodeId(raw: id).index] = 1 }
        view = NveSceneView(
            schema_hash: schema, frame_id: frameId, node_capacity: UInt32(active.rows.count),
            dirty_count: UInt32(dirty.count), removed_count: UInt32(removed.count),
            text_slab_len: UInt32(active.text.count), children_slab_len: UInt32(active.children.count),
            table_count: UInt32(tableViews.count), scroll_count: UInt32(scrollOffsets.count),
            scene_epoch: sceneEpoch, dirty_resource_count: UInt32(dirtyResources.count), moved_count: 0,
            paragraph_count: UInt32(active.paragraphs.count),
            paragraph_run_count: UInt32(active.paragraphRuns.count),
            paragraph_text_len: UInt32(active.paragraphText.count),
            overlay_count: UInt32(active.overlays.count),
            rows: pin(active.rows), rects: pin(active.rects),
            text_slab: pin(active.text), children_slab: pin(active.children), dirty_indices: pin(dirty),
            removed_ids: pin(removed), tables: pin(tableViews), scroll_offsets: pin(scrollOffsets),
            dirty_resources: pin(dirtyResources), moved_indices: nil,
            node_to_paragraph: active.paragraphs.isEmpty ? nil : pin(active.nodeToParagraph),
            paragraphs: pin(active.paragraphs),
            paragraph_runs: pin(active.paragraphRuns),
            paragraph_text: pin(active.paragraphText),
            overlays: pin(active.overlays), facts: UnsafePointer(facts.entries.baseAddress), fact_count: facts.count)
        return view
    }

    fileprivate func status() -> Int32 {
        guard let code = failNextWith else { return 0 }
        failNextWith = nil
        return code
    }

    fileprivate func drain() -> NveEventBatch {
        let current = emitted
        emitted = EventBatchBuilder()
        guard !current.isEmpty else {
            return NveEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0)
        }
        let words: [UInt64] = current.withRecordWords { Array($0) }
        let recPtr = pin(words).map { UnsafeRawPointer($0).assumingMemoryBound(to: CNveAbi.NveEvent.self) }
        let bytesPtr = pin(current.bytes)
        return NveEventBatch(
            events: recPtr,
            bytes: bytesPtr,
            event_count: UInt32(current.count),
            bytes_len: UInt32(current.bytes.count)
        )
    }

    /// Fires the installed paragraph measurer like runtime layout would.
    func measureText(_ s: String, size: Float, weight: UInt16, maxWidth: Float, family: String = "") -> (width: Float, height: Float)? {
        guard let fn = measurer.0 else { return nil }
        var s = s, family = family
        var w: Float = -1, h: Float = -1
        family.withUTF8 { f in
            s.withUTF8 { tb in
                var run = NveTextRun.sized(textLen: UInt32(tb.count), size: size, weight: weight)
                run.font_family_off = 0
                run.font_family_len = UInt32(f.count)
                run.line_height_unit = UInt8(NVE_LINE_HEIGHT_AUTO)
                withUnsafePointer(to: &run) { runPtr in
                    var pv = NveTextParagraphView()
                    pv.text = NveStrSlice(ptr: tb.baseAddress, len: tb.count)
                    pv.runs = runPtr
                    pv.run_count = 1
                    pv.font_families_slab = NveStrSlice(ptr: f.baseAddress, len: f.count)
                    fn(measurer.2, &pv, maxWidth, &w, &h)
                }
            }
        }
        return (w, h)
    }

    static let api: UnsafePointer<NveRuntimeApi> = {
        var a = NveRuntimeApi()
        a.abi_version = NVE_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NveRuntimeApi>.size)
        a.schema_hash = NVE_RUNTIME_SCHEMA_HASH
        a.create = { cfg in
            MockRuntime.shared.creates += 1
            let sid = cfg?.pointee.surface_id ?? 1
            return UnsafeMutableRawPointer(bitPattern: 0x1000 + Int(sid))
        }
        a.destroy = { _ in MockRuntime.shared.destroys += 1 }
        a.set_wake_callback = { _, cb, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 { m.wake = (cb, ctx) }
            return st
        }
        a.set_viewport = { _, w, h, s in MockRuntime.shared.viewports.append((w, h, s)); return 0 }
        a.attach_app_interface = { _, fn in
            if fn == nil { MockRuntime.shared.detaches += 1 } else { MockRuntime.shared.attaches += 1 }
            return MockRuntime.shared.status()
        }
        a.submit_nve2 = { _, _ in 0 }
        a.tick = { _, _, changed in
            let m = MockRuntime.shared
            m.ticks += 1
            changed?.pointee = m.tickChanged ? 1 : 0
            return m.status()
        }
        a.dispatch_events = { _, batch, changed in
            let decoded = (try? EventBatchReader.validate(batch: batch).decodeEvents()) ?? []
            MockRuntime.shared.dispatched.append(decoded)
            MockRuntime.shared.onDispatchEvents?(decoded)
            changed?.pointee = 1
            return 0
        }
        a.hit_test = { _, _, _, out in out?.pointee = MockRuntime.shared.hitResult; return 0 }
        a.scroll_by = { _, node, dx, dy, ox, oy in
            let m = MockRuntime.shared
            let cur = m.scroll[node] ?? (0, 0)
            let next = (max(0, cur.0 + dx), max(0, cur.1 + dy))
            m.scroll[node] = next
            ox?.pointee = next.0
            oy?.pointee = next.1
            return 0
        }
        a.scene_acquire = { h, out in
            let m = MockRuntime.shared
            m.acquires += 1
            let sid = h.map { UInt32(max(0, Int(bitPattern: $0) - 0x1000)) }
            let target = sid.flatMap { m.scenesBySurface[$0] }
            out?.pointee = m.publish(target)
            return 0
        }
        a.scene_release = { _ in MockRuntime.shared.releases += 1; return 0 }
        a.get_metrics = { _, out in
            var metrics = NveRuntimeMetrics()
            metrics.frame_id = MockRuntime.shared.frameId
            out?.pointee = metrics
            return 0
        }
        a.pair_connect = { _, uri, _ in
            let m = MockRuntime.shared
            m.pairedUri = String(decoding: UnsafeBufferPointer(start: uri.ptr, count: uri.len), as: UTF8.self)
            m.paired = m.failNextWith == nil
            return m.status()
        }
        a.pair_disconnect = { _ in MockRuntime.shared.paired = false; return 0 }
        a.pair_is_connected = { _ in MockRuntime.shared.paired ? 1 : 0 }
        a.set_props = { _, _, count, changed in
            MockRuntime.shared.propCounts.append(count)
            changed?.pointee = 1
            return MockRuntime.shared.status()
        }
        a.drain_emitted_events = { _, out in out?.pointee = MockRuntime.shared.drain(); return 0 }
        a.apply_hot_patch = { _, patch, changed in
            MockRuntime.shared.patches.append(patch.len)
            changed?.pointee = 1
            return 0
        }
        a.snapshot_state = { _, out in
            let m = MockRuntime.shared
            out?.pointee = m.state.withUnsafeBufferPointer { NveBufferSlice(ptr: $0.baseAddress, len: $0.count) }
            return 0
        }
        a.restore_state = { _, s in
            MockRuntime.shared.restored = Array(UnsafeBufferPointer(start: s.ptr, count: s.len))
            return 0
        }
        a.set_paragraph_measurer = { _, cb, ht, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 { m.measurer = (cb, ht, ctx) }
            return st
        }
        a.resource_payload = { _, id, kind, out in
            let m = MockRuntime.shared
            m.resourcePayloadCalls += 1
            guard m.acquires > m.releases else { return Int32(NVE_RUNTIME_INVALID_ARG.rawValue) }
            guard let bytes = m.resources[id] else { return Int32(NveRuntimeError.notFound) }
            kind?.pointee = m.resourceKinds[id] ?? Key64.of("nve.res.image_src").value
            out?.pointee = NveBufferSlice(ptr: m.pin(bytes), len: bytes.count)
            return 0
        }
        a.load_app_module = { _, path, carry in
            let m = MockRuntime.shared
            m.loads.append((String(decoding: UnsafeBufferPointer(start: path.ptr, count: path.len), as: UTF8.self), carry))
            return m.status()
        }
        a.save_state_file = { _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { out, cap in
            let msg = Array(MockRuntime.shared.lastError.utf8)
            if let out, cap > 0 {
                let n = min(cap - 1, msg.count)
                msg.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: n) }
                out[n] = 0
            }
            return msg.count
        }
        a.measure_surface = { _, constraintsPtr, flags, out in
            let m = MockRuntime.shared
            let c = constraintsPtr?.pointee ?? NveSizeConstraints(min_w: 0, min_h: 0, max_w: .infinity, max_h: .infinity)
            if let constraintsPtr { m.measuredConstraints.append((constraintsPtr.pointee, flags)) }
            m.measureCalls.append((c, flags))
            let st = m.status()
            guard st == 0 else { return st }
            if let handler = m.measureHandler {
                out?.pointee = handler(c, flags)
            } else if m.scene.rects.count > NodeId.root.index {
                let root = m.scene.rects[NodeId.root.index]
                let ideal = (flags & UInt32(NVE_MEASURE_FLAG_IDEAL)) != 0
                let w = ideal ? root.width : min(max(root.width, c.min_w), c.max_w)
                let h = ideal ? root.height : min(max(root.height, c.min_h), c.max_h)
                out?.pointee = NveSurfaceMeasure(width: w, height: h, first_baseline: .nan, last_baseline: .nan)
            } else {
                out?.pointee = NveSurfaceMeasure(width: 120, height: 40, first_baseline: 28, last_baseline: 36)
            }
            return 0
        }
        a.set_intrinsic_size_invalidated_callback = { _, cb, ctx in
            let m = MockRuntime.shared
            let st = (cb == nil ? m.failCallbackClearWith : nil) ?? m.status()
            if st == 0 {
                m.intrinsicSize = (cb, ctx)
                m.intrinsicInvalidated = (cb, ctx)
                if cb == nil {
                    m.intrinsicInvalidatedClearCount += 1
                } else {
                    m.intrinsicInvalidatedSetCount += 1
                }
            }
            return st
        }
        a.save_frame0_file = { _, path, buildId, envHash in
            let m = MockRuntime.shared
            let s = path.ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: path.len), as: UTF8.self) } ?? ""
            m.frame0Saves.append((s, buildId, envHash))
            return m.status()
        }
        a.boot_frame0_file = { _, path, buildId, envHash in
            let m = MockRuntime.shared
            let s = path.ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: path.len), as: UTF8.self) } ?? ""
            m.frame0FileBoots.append((s, buildId, envHash))
            return m.failNextWith != nil ? m.status() : m.frame0DefaultStatus
        }
        a.boot_frame0_bytes = { _, buf, buildId, envHash in
            let m = MockRuntime.shared
            m.frame0BytesBoots.append((buf.len, buildId, envHash))
            return m.failNextWith != nil ? m.status() : m.frame0DefaultStatus
        }
        a.set_host_callbacks = { _, cb in
            let m = MockRuntime.shared
            m.hostCallbackSets.append(cb != nil)
            return m.status()
        }
        a.complete_host_request = { _, reqId, status, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.completedRequests.append((reqId, status, bytes))
            return m.status()
        }
        a.push_host_event = { _, serviceId, eventId, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.pushedEvents.append((serviceId, eventId, bytes))
            return m.status()
        }
        a.publish_host_channel = { _, channelId, flags, payload in
            let m = MockRuntime.shared
            let bytes = payload.ptr.map { Array(UnsafeBufferPointer(start: $0, count: payload.len)) } ?? []
            m.publishedChannels.append((channelId, flags, bytes))
            return m.status()
        }
        a.register_host_ops = { ifaceId, _, _, _ in
            MockRuntime.shared.registeredInterfaces.append(ifaceId)
            return Int32(NVE_MOD_OK.rawValue)
        }
        a.unregister_host_ops = { ifaceId, _, _ in
            MockRuntime.shared.unregisteredInterfaces.append(ifaceId)
            return 1
        }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in Int32(NVE_MOD_OK.rawValue) }
        a.direct_surface_token = { _, outToken in
            guard let outToken else { return Int32(NVE_RUNTIME_INVALID_ARG.rawValue) }
            outToken.pointee = NveSurfaceToken(surface_id: 1, reload_gen: 1)
            return Int32(NVE_RUNTIME_OK.rawValue)
        }
        a.hit_test_painted = { _, _, _, out in
            out?.pointee = MockRuntime.shared.hitResult
            return MockRuntime.shared.paintedHitStatus
        }
        a.module_load = { path in
            guard path.ptr != nil, path.len > 0 else { return nil }
            return MockRuntime.moduleHandle
        }
        a.module_from_interface = { fn in
            guard fn != nil else { return nil }
            return MockRuntime.moduleHandle
        }
        a.module_destroy = { _ in }
        a.attach_module = { _, module, _, _ in
            guard module != nil else { return Int32(NVE_RUNTIME_INVALID_ARG.rawValue) }
            MockRuntime.shared.attaches += 1
            return MockRuntime.shared.status()
        }
        a.module_reload = { module, path, _ in
            guard module != nil, path.ptr != nil, path.len > 0 else {
                return Int32(NVE_RUNTIME_INVALID_ARG.rawValue)
            }
            return MockRuntime.shared.status()
        }
        a.load_app_module_symbol = { _, path, _, carry in
            let m = MockRuntime.shared
            m.loads.append((String(decoding: UnsafeBufferPointer(start: path.ptr, count: path.len), as: UTF8.self), carry))
            return m.status()
        }
        let p = UnsafeMutablePointer<NveRuntimeApi>.allocate(capacity: 1)
        p.initialize(to: a)
        return UnsafePointer(p)
    }()
}
