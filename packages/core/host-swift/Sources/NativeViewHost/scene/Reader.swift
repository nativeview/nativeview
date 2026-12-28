/// Validated zero-copy reader over a borrowed `NvSceneView` (`scene_acquire` /
/// `scene_release` of `libnv_runtime`).
///
/// Generic over the generated C structs (`extension NvSceneView: SceneViewABI {}`,
/// `extension NvNodeRow: NodeRowABI {}`, `extension NvLayoutRect: LayoutRectABI {}`), so this
/// zero-dependency package never hard-codes the record layouts. `open` validates, in
/// O(changed + tables) (never O(capacity)), the schema hash, every pointer/count pair (null,
/// address-space fit, alignment), the text slab's UTF-8, every dirty / moved index (`< capacity`),
/// the strict order of scroll offsets and dirty resources, and every published table (layout,
/// slot `0..<128`, unique slot) once, like the C++ / Dart / TS / Java readers; child spans are
/// checked when read. Later reads are O(1) (scroll lookups O(log n)) with no allocation.
/// Per-session validation cache for `SceneReader.open(_:expectedSchema:cache:)`.
///
/// Skips O(`text_slab_len`) UTF-8 validation and O(`node_capacity + paragraphs`) paragraph slab
/// validation on steady-state frames when `scene_epoch`, the monotonic non-zero producer epoch
/// (`text_slab_epoch` / `paragraph_epoch`), and every backing slab address and length match the
/// previously accepted frame. Any rejected frame resets the cache immediately.
public struct SceneValidationCache: Sendable {
    public private(set) var valid: Bool = false
    public private(set) var lastTextSlabCached: Bool = false
    public private(set) var lastParagraphCached: Bool = false

    private var sceneEpoch: UInt32 = 0
    private var textSlabEpoch: UInt64 = 0
    private var textSlabAddr: UInt = 0
    private var textSlabLen: UInt32 = 0
    private var paragraphEpoch: UInt64 = 0
    private var nodeCapacity: UInt32 = 0
    private var nodeToParagraphAddr: UInt = 0
    private var paragraphsAddr: UInt = 0
    private var paragraphCount: UInt32 = 0
    private var paragraphRunsAddr: UInt = 0
    private var paragraphRunCount: UInt32 = 0
    private var paragraphTextAddr: UInt = 0
    private var paragraphTextLen: UInt32 = 0

    public init() {}

    public mutating func reset() {
        self = SceneValidationCache()
    }

    @inline(__always)
    fileprivate func matchesTextSlab(
        sceneEpoch: UInt32,
        textSlabEpoch: UInt64,
        textSlabAddr: UInt,
        textSlabLen: UInt32
    ) -> Bool {
        valid
            && self.sceneEpoch == sceneEpoch
            && textSlabEpoch != 0
            && self.textSlabEpoch == textSlabEpoch
            && self.textSlabAddr == textSlabAddr
            && self.textSlabLen == textSlabLen
    }

    @inline(__always)
    fileprivate func matchesParagraphs(
        textSlabMatched: Bool,
        paragraphEpoch: UInt64,
        nodeCapacity: UInt32,
        nodeToParagraphAddr: UInt,
        paragraphsAddr: UInt,
        paragraphCount: UInt32,
        paragraphRunsAddr: UInt,
        paragraphRunCount: UInt32,
        paragraphTextAddr: UInt,
        paragraphTextLen: UInt32
    ) -> Bool {
        textSlabMatched
            && paragraphEpoch != 0
            && self.paragraphEpoch == paragraphEpoch
            && self.nodeCapacity == nodeCapacity
            && self.nodeToParagraphAddr == nodeToParagraphAddr
            && self.paragraphsAddr == paragraphsAddr
            && self.paragraphCount == paragraphCount
            && self.paragraphRunsAddr == paragraphRunsAddr
            && self.paragraphRunCount == paragraphRunCount
            && self.paragraphTextAddr == paragraphTextAddr
            && self.paragraphTextLen == paragraphTextLen
    }

    @inline(__always)
    fileprivate mutating func commit(
        sceneEpoch: UInt32,
        textSlabEpoch: UInt64,
        textSlabAddr: UInt,
        textSlabLen: UInt32,
        paragraphEpoch: UInt64,
        nodeCapacity: UInt32,
        nodeToParagraphAddr: UInt,
        paragraphsAddr: UInt,
        paragraphCount: UInt32,
        paragraphRunsAddr: UInt,
        paragraphRunCount: UInt32,
        paragraphTextAddr: UInt,
        paragraphTextLen: UInt32,
        textSlabCached: Bool,
        paragraphCached: Bool
    ) {
        self.valid = true
        self.sceneEpoch = sceneEpoch
        self.textSlabEpoch = textSlabEpoch
        self.textSlabAddr = textSlabAddr
        self.textSlabLen = textSlabLen
        self.paragraphEpoch = paragraphEpoch
        self.nodeCapacity = nodeCapacity
        self.nodeToParagraphAddr = nodeToParagraphAddr
        self.paragraphsAddr = paragraphsAddr
        self.paragraphCount = paragraphCount
        self.paragraphRunsAddr = paragraphRunsAddr
        self.paragraphRunCount = paragraphRunCount
        self.paragraphTextAddr = paragraphTextAddr
        self.paragraphTextLen = paragraphTextLen
        self.lastTextSlabCached = textSlabCached
        self.lastParagraphCached = paragraphCached
    }
}

public struct SceneReader<View: SceneViewABI> {
    public let frameId: UInt64
    /// Bumped on every runtime scene reset: node / resource ids and caches of an earlier epoch are stale.
    public let sceneEpoch: UInt32
    /// Monotonic `text_slab` epoch (`0` = uncached).
    public let textSlabEpoch: UInt64
    /// Monotonic paragraph slab epoch (`0` = uncached).
    public let paragraphEpoch: UInt64
    /// `node_capacity` rows; slot 0 is the reserved null slot, live slots carry `nodeRowFlagLive`.
    public let rows: UnsafeBufferPointer<View.Row>
    /// `node_capacity` absolute layout boxes indexed by slot.
    public let rects: UnsafeBufferPointer<View.Rect>
    public let textSlab: UnsafeBufferPointer<UInt8>
    /// Raw child `NodeId`s (`NvNodeRow.child_off ..< child_off + child_len`).
    public let childrenSlab: UnsafeBufferPointer<UInt32>
    /// Slot indices created, or whose row, tables or children changed on `frameId`.
    public let dirtyIndices: UnsafeBufferPointer<UInt32>
    /// Live slot indices not in `dirtyIndices` whose box relative to the parent's rect (origin,
    /// width, height) changed on `frameId`: re-apply only position / size. A moved node's
    /// descendants are not listed (their parent-relative boxes held; `rects` are still absolute).
    public let movedIndices: UnsafeBufferPointer<UInt32>
    /// Raw `NodeId`s removed on `frameId`.
    public let removedIds: UnsafeBufferPointer<UInt32>
    public let tables: UnsafeBufferPointer<View.Table>
    /// Visual child shift of every scroll container (rects are absolute and pre-scroll).
    public let scrollOffsets: UnsafeBufferPointer<View.Scroll>
    /// Live resource ids (re)defined on `frameId` (created, recycled, rewritten): caches keyed by
    /// resource id drop exactly these.
    public let dirtyResources: UnsafeBufferPointer<UInt32>
    /// Dense `NodeIndex -> paragraph slot` (`paragraphNone` = not a paragraph root).
    public let nodeToParagraph: UnsafeBufferPointer<UInt32>
    /// Compiled paragraph spans (`NvSceneView.paragraphs`).
    public let paragraphs: UnsafeBufferPointer<View.ParagraphSpan>
    /// Compiled text runs (`NvSceneView.paragraph_runs`).
    public let paragraphRuns: UnsafeBufferPointer<View.TextRun>
    /// Compiled multi-run paragraph UTF-8 text slab (`NvSceneView.paragraph_text`).
    public let paragraphText: UnsafeBufferPointer<UInt8>
    /// Open top-layer overlays in back-to-front paint/hit-test order (`NvSceneView.overlays`).
    public let overlays: UnsafeBufferPointer<View.OverlayItem>
    /// Active per-node parameter overrides sorted strictly ascending by `(node_id, key)`.
    public let paramOverrides: UnsafeBufferPointer<View.ParamOverride>
    /// The validated scene facts (`topLayerStates`, `closeTarget`, `topmostModal`; read node states via `topLayerState(for:)`).
    public let facts: SceneFacts

    /// Validates the view behind `pointer` (as filled by `scene_acquire`).
    public static func open(_ pointer: UnsafePointer<View>?, expectedSchema: Key64) throws(SceneError) -> Self {
        guard let pointer else { throw .nullView }
        return try open(pointer.pointee, expectedSchema: expectedSchema)
    }

    /// Validates the view behind `pointer` using a per-session `cache`; resets `cache` on any failure.
    public static func open(
        _ pointer: UnsafePointer<View>?,
        expectedSchema: Key64,
        cache: inout SceneValidationCache
    ) throws(SceneError) -> Self {
        guard let pointer else {
            cache.reset()
            throw .nullView
        }
        return try open(pointer.pointee, expectedSchema: expectedSchema, cache: &cache)
    }

    public static func open(_ v: View, expectedSchema: Key64) throws(SceneError) -> Self {
        try openImpl(v, expectedSchema: expectedSchema, cache: nil)
    }

    /// Validates `v` using a per-session `cache`, skipping steady-state UTF-8 and paragraph
    /// re-validation when epochs and slab pointers match. Any thrown error resets `cache`.
    public static func open(
        _ v: View,
        expectedSchema: Key64,
        cache: inout SceneValidationCache
    ) throws(SceneError) -> Self {
        do {
            return try openImpl(v, expectedSchema: expectedSchema, cache: &cache)
        } catch {
            cache.reset()
            throw error
        }
    }

    private static func openImpl(
        _ v: View,
        expectedSchema: Key64,
        cache: UnsafeMutablePointer<SceneValidationCache>?
    ) throws(SceneError) -> Self {
        guard v.schema_hash == expectedSchema.value else {
            throw .schemaMismatch(expected: expectedSchema, actual: Key64(v.schema_hash))
        }
        let rows = try buffer(v.rows, v.node_capacity)
        let rects = try buffer(v.rects, v.node_capacity)
        let text = try buffer(v.text_slab, v.text_slab_len)
        let children = try buffer(v.children_slab, v.children_slab_len)
        let dirty = try buffer(v.dirty_indices, v.dirty_count)
        let moved = try buffer(v.moved_indices, v.moved_count)
        let removed = try buffer(v.removed_ids, v.removed_count)
        let tables = try buffer(v.tables, v.table_count)
        let scrolls = try buffer(v.scroll_offsets, v.scroll_count)
        let dirtyResources = try buffer(v.dirty_resources, v.dirty_resource_count)
        let nodeToParaCount = (v.paragraph_count > 0 || v.node_to_paragraph != nil) ? v.node_capacity : 0
        let nodeToParagraph = try buffer(v.node_to_paragraph, nodeToParaCount)
        let paragraphs = try buffer(v.paragraphs, v.paragraph_count)
        let paragraphRuns = try buffer(v.paragraph_runs, v.paragraph_run_count)
        let paragraphText = try buffer(v.paragraph_text, v.paragraph_text_len)
        let overlays = try buffer(v.overlays, v.overlay_count)
        let paramOverrides = try buffer(v.param_overrides, v.param_override_count)
        _ = try buffer(v.facts, v.fact_count)

        let textAddr = UInt(bitPattern: v.text_slab)
        let n2pAddr = UInt(bitPattern: v.node_to_paragraph)
        let paraAddr = UInt(bitPattern: v.paragraphs)
        let runAddr = UInt(bitPattern: v.paragraph_runs)
        let paraTextAddr = UInt(bitPattern: v.paragraph_text)

        let textSlabMatched = cache?.pointee.matchesTextSlab(
            sceneEpoch: v.scene_epoch,
            textSlabEpoch: v.text_slab_epoch,
            textSlabAddr: textAddr,
            textSlabLen: v.text_slab_len
        ) ?? false
        let paragraphMatched = cache?.pointee.matchesParagraphs(
            textSlabMatched: textSlabMatched,
            paragraphEpoch: v.paragraph_epoch,
            nodeCapacity: v.node_capacity,
            nodeToParagraphAddr: n2pAddr,
            paragraphsAddr: paraAddr,
            paragraphCount: v.paragraph_count,
            paragraphRunsAddr: runAddr,
            paragraphRunCount: v.paragraph_run_count,
            paragraphTextAddr: paraTextAddr,
            paragraphTextLen: v.paragraph_text_len
        ) ?? false

        if !textSlabMatched {
            guard Utf8.isValid(UnsafeRawBufferPointer(text)) else { throw .invalidUtf8 }
        }
        if !paragraphMatched {
            guard Utf8.isValid(UnsafeRawBufferPointer(paragraphText)) else { throw .invalidUtf8 }
        }
        let outOfRange = { (index: UInt32) in index >= v.node_capacity }
        guard !dirty.contains(where: outOfRange), !moved.contains(where: outOfRange) else { throw .nodeIndexOutOfRange }
        guard strictlyAscending(scrolls, \.node_id), strictlyAscending(dirtyResources, \.self) else { throw .unsortedIds }
        for i in 0..<paramOverrides.count {
            let cur = paramOverrides[i]
            guard cur.kind <= nvParamOverrideKindMax else { throw .invalidParamOverride }
            if i > 0 {
                let prev = paramOverrides[i - 1]
                guard prev.node_id < cur.node_id || (prev.node_id == cur.node_id && prev.key < cur.key) else {
                    throw .invalidParamOverride
                }
            }
        }
        var seen: (lo: UInt64, hi: UInt64) = (0, 0)
        for (i, t) in tables.enumerated() {
            guard TableReader(view: t) != nil, t.slot < 128 else { throw .invalidTable(index: i) }
            let bit = UInt64(1) << UInt64(t.slot & 63)
            let taken = t.slot < 64 ? seen.lo & bit : seen.hi & bit
            guard taken == 0 else { throw .invalidTable(index: i) }
            if t.slot < 64 { seen.lo |= bit } else { seen.hi |= bit }
        }
        // Seal paragraph slabs at ingress: mapping indices, span slices, monotonic UTF-8 run
        // partitions, and run font-family slices are verified once here.
        if !paragraphMatched {
            for slot in nodeToParagraph where slot != paragraphNone {
                guard UInt64(slot) < UInt64(paragraphs.count) else { throw .invalidParagraph }
            }
            for span in paragraphs {
                let slab = (span.flags & paragraphFlagStoreTextSlab) != 0 ? text : paragraphText
                guard let (tStart, tEnd) = Self.range(span.text_off, span.text_len, within: slab.count),
                      Self.isBoundary(tStart, in: slab), Self.isBoundary(tEnd, in: slab),
                      let (fStart, fEnd) = Self.range(span.full_text_off, span.full_text_len, within: slab.count),
                      Self.isBoundary(fStart, in: slab), Self.isBoundary(fEnd, in: slab),
                      let (rStart, rEnd) = Self.range(span.run_off, span.run_len, within: paragraphRuns.count)
                else { throw .invalidParagraph }
                if span.text_len == 0 && span.run_len > 0 { throw .invalidParagraph }
                var cursor: UInt32 = 0
                for idx in rStart..<rEnd {
                    let run = paragraphRuns[idx]
                    guard run.text_off == cursor, run.text_len <= span.text_len - cursor else { throw .invalidParagraph }
                    cursor += run.text_len
                    guard Self.isBoundary(tStart + Int(cursor), in: slab) else { throw .invalidParagraph }
                }
                guard cursor == span.text_len else { throw .invalidParagraph }
            }
        }
        func isLive(_ raw: UInt32) -> Bool {
            let nid = NodeId(raw: raw)
            guard nid.index > 0, nid.index < rows.count else { return false }
            return rows[nid.index].isLive && rows[nid.index].generation == nid.generation
        }
        let facts: SceneFacts
        do {
            facts = try SceneFacts.resolve(v.facts, count: v.fact_count, nodeCapacity: v.node_capacity, isLive: isLive)
        } catch {
            throw .invalidSceneFact(error)
        }
        for ov in overlays {
            let idx = NodeId(raw: ov.node_id).index
            guard isLive(ov.node_id), ov.anchor_node_id == 0 || isLive(ov.anchor_node_id) else { throw .invalidOverlay }
            guard ov.x.isFinite, ov.y.isFinite, ov.width.isFinite, ov.height.isFinite,
                  ov.width >= 0, ov.height >= 0
            else { throw .invalidOverlay }
            guard UInt32(ov.layer) <= nvOverlayLayerMax, UInt32(ov.placement) <= nvOverlayPlacementMax,
                  UInt32(ov.flags) & ~nvOverlayFlagMask == 0
            else { throw .invalidOverlay }
            guard UInt32(facts.topLayerStatesAt(UInt32(idx))) == nvTopLayerStateHoisted else { throw .invalidTopLayerState }
        }
        // The close target and the topmost modal are open overlays (liveness checked by resolve).
        for root in [facts.closeTarget, facts.topmostModal] where root != 0 {
            guard UInt32(facts.topLayerStatesAt(UInt32(NodeId(raw: root).index))) == nvTopLayerStateHoisted else {
                throw .invalidTopLayerState
            }
        }
        guard TopLayerPolicy.idsUnique(overlays) else { throw .invalidOverlay }
        cache?.pointee.commit(
            sceneEpoch: v.scene_epoch,
            textSlabEpoch: v.text_slab_epoch,
            textSlabAddr: textAddr,
            textSlabLen: v.text_slab_len,
            paragraphEpoch: v.paragraph_epoch,
            nodeCapacity: v.node_capacity,
            nodeToParagraphAddr: n2pAddr,
            paragraphsAddr: paraAddr,
            paragraphCount: v.paragraph_count,
            paragraphRunsAddr: runAddr,
            paragraphRunCount: v.paragraph_run_count,
            paragraphTextAddr: paraTextAddr,
            paragraphTextLen: v.paragraph_text_len,
            textSlabCached: textSlabMatched,
            paragraphCached: paragraphMatched
        )
        return Self(
            frameId: v.frame_id, sceneEpoch: v.scene_epoch, textSlabEpoch: v.text_slab_epoch,
            paragraphEpoch: v.paragraph_epoch, rows: rows, rects: rects, textSlab: text,
            childrenSlab: children, dirtyIndices: dirty, movedIndices: moved, removedIds: removed, tables: tables,
            scrollOffsets: scrolls, dirtyResources: dirtyResources, nodeToParagraph: nodeToParagraph,
            paragraphs: paragraphs, paragraphRuns: paragraphRuns, paragraphText: paragraphText,
            overlays: overlays, paramOverrides: paramOverrides, facts: facts)
    }

    /// Active parameter overrides for packed `nodeId` (O(log N), zero allocations).
    public func paramOverrides(for nodeId: UInt32) -> UnsafeBufferPointer<View.ParamOverride> {
        var lo = 0, hi = paramOverrides.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if paramOverrides[mid].node_id < nodeId { lo = mid + 1 } else { hi = mid }
        }
        let start = lo
        hi = paramOverrides.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if paramOverrides[mid].node_id <= nodeId { lo = mid + 1 } else { hi = mid }
        }
        return start < lo
            ? UnsafeBufferPointer(rebasing: paramOverrides[start..<lo])
            : UnsafeBufferPointer(start: nil, count: 0)
    }

    /// O(1) top-layer state of packed `id`; `.none` for stale or out-of-range ids. Hosts never
    /// walk ancestors to find closed overlays.
    public func topLayerState(for id: NodeId) -> TopLayerState {
        let idx = id.index
        guard idx < rows.count, rows[idx].generation == id.generation else { return .none }
        return TopLayerState(rawValue: facts.topLayerStatesAt(UInt32(idx))) ?? .none
    }

    /// Open top-layer overlay for packed `id`, or `nil` when not an open top-layer overlay.
    public func overlay(for id: NodeId) -> View.OverlayItem? {
        for ov in overlays where ov.node_id == id.raw {
            return ov
        }
        return nil
    }

    /// Visual child shift of scroll container `id` (`(0, 0)` when it has none), O(log scroll
    /// containers): `open` checked the ids are strictly ascending.
    public func scrollOffset(for id: NodeId) -> (x: Float, y: Float) {
        var lo = 0
        var hi = scrollOffsets.count
        while lo < hi {
            let mid = (lo + hi) / 2
            let at = scrollOffsets[mid].node_id
            if at == id.raw { return (scrollOffsets[mid].x, scrollOffsets[mid].y) }
            if at < id.raw { lo = mid + 1 } else { hi = mid }
        }
        return (0, 0)
    }

    public var nodeCapacity: Int { rows.count }

    public func row(_ index: Int) -> View.Row? { rows.indices.contains(index) ? rows[index] : nil }
    public func rect(_ index: Int) -> View.Rect? { rects.indices.contains(index) ? rects[index] : nil }
    public func isLive(_ index: Int) -> Bool { row(index)?.isLive ?? false }
    public func isInline(_ index: Int) -> Bool { row(index)?.isInline ?? false }

    public func paragraphSpan(forNode index: Int) -> View.ParagraphSpan? {
        guard !paragraphs.isEmpty, let nid = nodeId(at: index), nodeToParagraph.indices.contains(index) else {
            return nil
        }
        let slot = nodeToParagraph[index]
        guard slot != paragraphNone, Int(slot) < paragraphs.count else { return nil }
        let span = paragraphs[Int(slot)]
        guard span.owner_node_id == nid.raw else { return nil }
        return span
    }

    /// Painted UTF-8 text of `span`: the `text-overflow` truncated text with its mark while a cut
    /// is applied.
    public func paragraphTextBytes(for span: View.ParagraphSpan) -> UnsafeBufferPointer<UInt8>? {
        paragraphSlice(span, span.text_off, span.text_len)
    }

    public func paragraphTextString(for span: View.ParagraphSpan) -> String? {
        paragraphTextBytes(for: span).map { String(decoding: $0, as: UTF8.self) }
    }

    /// Logical (never truncated) text of `span`: what assistive technology reads.
    public func paragraphFullTextString(for span: View.ParagraphSpan) -> String? {
        paragraphSlice(span, span.full_text_off, span.full_text_len).map { String(decoding: $0, as: UTF8.self) }
    }

    private func paragraphSlice(_ span: View.ParagraphSpan, _ off: UInt32, _ len: UInt32) -> UnsafeBufferPointer<UInt8>? {
        let slab = (span.flags & paragraphFlagStoreTextSlab) != 0 ? textSlab : paragraphText
        guard let (start, end) = Self.range(off, len, within: slab.count) else { return nil }
        return UnsafeBufferPointer(rebasing: slab[start..<end])
    }

    public func paragraphRuns(for span: View.ParagraphSpan) -> UnsafeBufferPointer<View.TextRun>? {
        guard let (start, end) = Self.range(span.run_off, span.run_len, within: paragraphRuns.count) else { return nil }
        return UnsafeBufferPointer(rebasing: paragraphRuns[start..<end])
    }

    public func runTextBytes(for run: View.TextRun, in span: View.ParagraphSpan) -> UnsafeBufferPointer<UInt8>? {
        guard let pbytes = paragraphTextBytes(for: span),
              let (start, end) = Self.range(run.text_off, run.text_len, within: pbytes.count)
        else { return nil }
        return UnsafeBufferPointer(rebasing: pbytes[start..<end])
    }

    public func runTextString(for run: View.TextRun, in span: View.ParagraphSpan) -> String? {
        runTextBytes(for: run, in: span).map { String(decoding: $0, as: UTF8.self) }
    }

    /// Current `NodeId` of live slot `index`.
    public func nodeId(at index: Int) -> NodeId? {
        guard let r = row(index), r.isLive, let i = UInt32(exactly: index), i <= NodeId.maxIndex else { return nil }
        return NodeId(index: i, generation: r.generation)
    }

    /// Slot of `id` when it is live with a matching generation (stale ids resolve to `nil`).
    public func index(of id: NodeId) -> Int? {
        guard !id.isNull, let r = row(id.index), r.isLive, r.generation == id.generation else { return nil }
        return id.index
    }

    public func hasTable(_ index: Int, slot: UInt8) -> Bool { row(index)?.hasTable(slot: slot) ?? false }

    /// `textSlab[offset ..< offset + len]`; `nil` when out of range or not on UTF-8 boundaries.
    public func textBytes(offset: UInt32, len: UInt32) -> UnsafeBufferPointer<UInt8>? {
        guard let (start, end) = Self.range(offset, len, within: textSlab.count), isBoundary(start), isBoundary(end)
        else { return nil }
        return UnsafeBufferPointer(rebasing: textSlab[start..<end])
    }

    public func text(offset: UInt32, len: UInt32) -> String? {
        textBytes(offset: offset, len: len).map { String(decoding: $0, as: UTF8.self) }
    }

    /// Text of a `Str` field span (e.g. `nv.text.text`).
    public func text(_ span: StrSpan) -> String? { text(offset: span.offset, len: span.len) }

    /// `childrenSlab[offset ..< offset + count]`; `nil` when out of range.
    public func children(offset: UInt32, count: UInt32) -> UnsafeBufferPointer<UInt32>? {
        guard let (start, end) = Self.range(offset, count, within: childrenSlab.count) else { return nil }
        return UnsafeBufferPointer(rebasing: childrenSlab[start..<end])
    }

    /// Raw child ids of slot `index`; `nil` for an out-of-range slot or child span.
    public func children(of index: Int) -> UnsafeBufferPointer<UInt32>? {
        row(index).flatMap { children(offset: $0.child_off, count: $0.child_len) }
    }

    /// Visits `(index, row, rect)` for every in-range dirty slot in O(dirty).
    public func forEachDirty(_ visit: (Int, View.Row, View.Rect) throws -> Void) rethrows {
        for raw in dirtyIndices where UInt64(raw) < UInt64(rows.count) {
            try visit(Int(raw), rows[Int(raw)], rects[Int(raw)])
        }
    }

    public func table(_ index: Int) -> TableReader? {
        tables.indices.contains(index) ? TableReader(view: tables[index]) : nil
    }

    /// Published table with `key`, if any (O(tables)).
    public func table(key: Key64) -> TableReader? {
        tables.first { Key64(lo: $0.key_lo, hi: $0.key_hi) == key }.flatMap { TableReader(view: $0) }
    }

    /// Published table attached at process-local `slot` (e.g. a row's `primary_slot`), O(tables).
    public func table(slot: UInt8) -> TableReader? {
        tables.first { $0.slot == UInt32(slot) }.flatMap { TableReader(view: $0) }
    }

    /// Row of live node `index` in `table`, O(1), only when the node's `table_set` attaches `table`
    /// (unattached dense rows hold zeros, not defaults; sparse rows resolve via the paged row index).
    public func tableRow(_ table: TableReader, forNode index: Int) -> Int? {
        guard isLive(index), table.slot < 128, hasTable(index, slot: UInt8(table.slot)) else { return nil }
        return table.row(ofNode: index)
    }

    /// Per-table `EventSet<E>` listener bitmask attached to live node `index` (`0` if unattached).
    public func eventSet(_ table: TableReader, forNode index: Int, eventsWord: UInt8) -> UInt32 {
        guard let r = tableRow(table, forNode: index) else { return 0 }
        return table.eventSet(r, eventsWord: eventsWord)
    }

    /// `true` when live node `index` subscribes to `bit` in `table`'s `eventsWord`.
    public func hasEvent(_ table: TableReader, forNode index: Int, eventsWord: UInt8, bit: UInt32) -> Bool {
        (eventSet(table, forNode: index, eventsWord: eventsWord) & bit) != 0
    }

    /// Nearest row along `index`'s live ancestor chain (starting at `index`) that explicitly sets
    /// `field` in an `#[nv_table(inherited)]` table (e.g. `NvTables.Typography`). Non-inheriting
    /// fields check only `index`. Returns `nil` when no ancestor explicitly sets `field` (caller
    /// falls back to the table's generated `defaults`). Cycle-guarded and allocation-free.
    public func inheritedRow(_ table: TableReader, forNode index: Int, field: FieldSpec) -> Int? {
        if !field.inherits {
            guard let r = tableRow(table, forNode: index), table.isExplicit(r, field) else { return nil }
            return r
        }
        var current = index
        var depth = 0
        while isLive(current), depth < nodeCapacity {
            if let r = tableRow(table, forNode: current), table.isExplicit(r, field) {
                return r
            }
            guard let parent = row(current)?.parentId, let next = self.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
        return nil
    }

    /// Single-pass zero-allocation ancestor walk for an `#[nv_table(inherited)]` table starting at
    /// `index`. Calls `visit(row, freshExplicitMask)` for each ancestor carrying a row with at
    /// least one previously unresolved explicit bit (word 0), so a host resolves all inherited
    /// fields (such as `NvTables.Typography`) in one traversal. Bits in `noInheritMask`
    /// (`#[no_inherit]` fields) are visited only on `index` itself (`depth == 0`) and masked out
    /// on ancestors (`depth > 0`).
    public func forEachInheritedRow(
        _ table: TableReader,
        fromNode index: Int,
        noInheritMask: UInt32 = 0,
        _ visit: (_ row: Int, _ freshExplicitMask: UInt32) throws -> Void
    ) rethrows {
        var resolved: UInt32 = 0
        var current = index
        var depth = 0
        while isLive(current), depth < nodeCapacity {
            if let r = tableRow(table, forNode: current) {
                let mask = depth == 0 ? table.explicitMask(r) : (table.explicitMask(r) & ~noInheritMask)
                let fresh = mask & ~resolved
                if fresh != 0 {
                    try visit(r, fresh)
                    resolved |= fresh
                }
            }
            guard let parent = row(current)?.parentId, let next = self.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
    }

    /// `offset ..< offset + len` when it lies inside `0 ..< size`, computed in `UInt64` so no
    /// wire value can trap on 32-bit hosts.
    private static func range(_ offset: UInt32, _ len: UInt32, within size: Int) -> (Int, Int)? {
        let end = UInt64(offset) + UInt64(len)
        guard end <= UInt64(size) else { return nil }
        return (Int(offset), Int(end))
    }

    private static func isBoundary(_ at: Int, in slab: UnsafeBufferPointer<UInt8>) -> Bool {
        at == slab.count || slab[at] & 0xC0 != 0x80
    }

    private func isBoundary(_ at: Int) -> Bool { Self.isBoundary(at, in: textSlab) }

    private static func strictlyAscending<T>(_ items: UnsafeBufferPointer<T>, _ id: KeyPath<T, UInt32>) -> Bool {
        var previous: UInt32?
        for item in items {
            let next = item[keyPath: id]
            if let previous, next <= previous { return false }
            previous = next
        }
        return true
    }

    private static func buffer<T>(_ p: UnsafePointer<T>?, _ count: UInt32) throws(SceneError) -> UnsafeBufferPointer<T> {
        if count == 0 { return UnsafeBufferPointer(start: nil, count: 0) }
        guard let p, let n = TableReader.fitsAddressSpace(UInt64(count), stride: MemoryLayout<T>.stride)
        else { throw .nullSlab }
        guard UInt(bitPattern: p) % UInt(MemoryLayout<T>.alignment) == 0 else { throw .misalignedSlab }
        return UnsafeBufferPointer(start: p, count: n)
    }
}
