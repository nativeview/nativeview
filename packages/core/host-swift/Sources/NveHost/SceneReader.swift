/// Validated zero-copy reader over a borrowed `NveSceneView` (`scene_acquire` /
/// `scene_release` of `libnve_runtime`).
///
/// Generic over the generated C structs (`extension NveSceneView: SceneViewABI {}`,
/// `extension NveNodeRow: NodeRowABI {}`, `extension NveLayoutRect: LayoutRectABI {}`), so this
/// zero-dependency package never hard-codes the record layouts. `open` validates, in
/// O(changed + tables) (never O(capacity)), the schema hash, every pointer/count pair (null,
/// address-space fit, alignment), the text slab's UTF-8, every dirty / moved index (`< capacity`),
/// the strict order of scroll offsets and dirty resources, and every published table (layout,
/// slot `0..<128`, unique slot) once, like the C++ / Dart / TS / Java readers; child spans are
/// checked when read. Later reads are O(1) (scroll lookups O(log n)) with no allocation.

/// Shape of the generated C `NveNodeRow` (32 bytes, Rust `nve_store::NodeRow`).
public protocol NodeRowABI {
    /// 128-bit attached-table bitset as little-endian `u32` words (`[u32; 4]` imports as a tuple).
    var table_set: (UInt32, UInt32, UInt32, UInt32) { get }
    var parent: UInt32 { get }
    var child_off: UInt32 { get }
    var child_len: UInt32 { get }
    var generation: UInt8 { get }
    var primary_slot: UInt8 { get }
    var effects: UInt8 { get }
    var flags: UInt8 { get }
}

/// Shape of the generated C `NveLayoutRect` (16 bytes, absolute surface coordinates).
public protocol LayoutRectABI {
    var x: Float { get }
    var y: Float { get }
    var width: Float { get }
    var height: Float { get }
}

/// Shape of the generated C `NveScrollOffset` (12 bytes): the visual child shift of one scroll container.
public protocol ScrollOffsetABI {
    var node_id: UInt32 { get }
    var x: Float { get }
    var y: Float { get }
}

/// Shape of the generated C `NveTextRun` (48 bytes): one styled UTF-8 run inside a compiled paragraph.
public protocol TextRunABI {
    var text_off: UInt32 { get }
    var text_len: UInt32 { get }
    var node_id: UInt32 { get }
    var color: UInt32 { get }
    var background: UInt32 { get }
    var font_size: Float { get }
    var letter_spacing: Float { get }
    var line_height: Float { get }
    var font_family_off: UInt32 { get }
    var font_family_len: UInt32 { get }
    var font_weight: UInt16 { get }
    var line_height_unit: UInt8 { get }
    var font_style: UInt8 { get }
    var text_decoration: UInt8 { get }
    var vertical_align: UInt8 { get }
    var run_flags: UInt8 { get }
}

/// Shape of the generated C `NveTableCommand` (24 bytes): one imperative per-frame table command.
public protocol TableCommandABI {
    var table_key_lo: UInt32 { get }
    var table_key_hi: UInt32 { get }
    var node: UInt32 { get }
    var op: UInt32 { get }
    var payload_off: UInt32 { get }
    var payload_len: UInt32 { get }
}

public extension TableCommandABI {
    var tableKey: Key64 { Key64(lo: table_key_lo, hi: table_key_hi) }
}

/// Shape of the generated C `NveOverlayItem` (32 bytes): one open top-layer overlay in viewport coordinates.
public protocol OverlayItemABI {
    var node_id: UInt32 { get }
    var x: Float { get }
    var y: Float { get }
    var width: Float { get }
    var height: Float { get }
    var flags: UInt16 { get }
    var layer: UInt8 { get }
    var _pad: UInt8 { get }
    var backdrop_color: UInt32 { get }
    /// Live `NodeId` of the resolved anchor, `0` when unanchored.
    var anchor_node_id: UInt32 { get }
}

/// `flags` predicates over the generated `nveOverlayFlag*` bits.
public extension OverlayItemABI {
    var nodeId: NodeId { NodeId(raw: node_id) }
    var isModal: Bool { UInt32(flags) & nveOverlayFlagModal != 0 }
    var hasBackdropScrim: Bool { UInt32(flags) & nveOverlayFlagBackdropScrim != 0 }
    var lightDismiss: Bool { UInt32(flags) & nveOverlayFlagLightDismiss != 0 }
    /// Hosts forward `Escape` / Back as a `KeyDown`; the runtime closes the topmost escapable overlay.
    var closeOnEscape: Bool { UInt32(flags) & nveOverlayFlagCloseOnEscape != 0 }
    /// Scrim color, RGBA8888 `r | g<<8 | b<<16 | a<<24`.
    var backdropColor: UInt32 { backdrop_color }
}

/// `top_layer_states` scene-fact byte of one node (`NVE_TOP_LAYER_STATE_*`).
public enum TopLayerState: UInt8, Sendable {
    /// Not a top-layer root.
    case none = 0
    /// Effectively-open top-layer root (listed in `overlays`).
    case hoisted = 1
    /// Closed overlay root: keep its subtree alive but hidden.
    case hidden = 2
}

/// Shape of the generated C `NveParagraphSpan` (32 bytes): compact descriptor for one paragraph root.
public protocol ParagraphSpanABI {
    var owner_node_id: UInt32 { get }
    var text_off: UInt32 { get }
    var text_len: UInt32 { get }
    var run_off: UInt32 { get }
    var run_len: UInt32 { get }
    var max_lines: UInt32 { get }
    var text_align: UInt8 { get }
    var white_space: UInt8 { get }
    var word_break: UInt8 { get }
    var overflow_wrap: UInt8 { get }
    var base_direction: UInt8 { get }
    var flags: UInt8 { get }
}

/// Shape of the generated C `NveSceneView` (pointers implicitly unwrapped, as Swift imports C).
public protocol SceneViewABI {
    associatedtype Row: NodeRowABI
    associatedtype Rect: LayoutRectABI
    associatedtype Table: TableViewABI
    associatedtype Scroll: ScrollOffsetABI
    associatedtype ParagraphSpan: ParagraphSpanABI
    associatedtype TextRun: TextRunABI
    associatedtype TableCommand: TableCommandABI
    associatedtype OverlayItem: OverlayItemABI
    associatedtype Fact: SceneFactABI

    var schema_hash: UInt64 { get }
    var frame_id: UInt64 { get }
    var node_capacity: UInt32 { get }
    var dirty_count: UInt32 { get }
    var removed_count: UInt32 { get }
    var text_slab_len: UInt32 { get }
    var children_slab_len: UInt32 { get }
    var table_count: UInt32 { get }
    var scroll_count: UInt32 { get }
    var scene_epoch: UInt32 { get }
    var dirty_resource_count: UInt32 { get }
    var moved_count: UInt32 { get }
    var paragraph_count: UInt32 { get }
    var paragraph_run_count: UInt32 { get }
    var paragraph_text_len: UInt32 { get }
    var command_count: UInt32 { get }
    var command_bytes_len: UInt32 { get }
    var overlay_count: UInt32 { get }
    var rows: UnsafePointer<Row>! { get }
    var rects: UnsafePointer<Rect>! { get }
    var text_slab: UnsafePointer<UInt8>! { get }
    var children_slab: UnsafePointer<UInt32>! { get }
    var dirty_indices: UnsafePointer<UInt32>! { get }
    var removed_ids: UnsafePointer<UInt32>! { get }
    var tables: UnsafePointer<Table>! { get }
    var scroll_offsets: UnsafePointer<Scroll>! { get }
    var dirty_resources: UnsafePointer<UInt32>! { get }
    var moved_indices: UnsafePointer<UInt32>! { get }
    var node_to_paragraph: UnsafePointer<UInt32>! { get }
    var paragraphs: UnsafePointer<ParagraphSpan>! { get }
    var paragraph_runs: UnsafePointer<TextRun>! { get }
    var paragraph_text: UnsafePointer<UInt8>! { get }
    var commands: UnsafePointer<TableCommand>! { get }
    var command_bytes: UnsafePointer<UInt8>! { get }
    var overlays: UnsafePointer<OverlayItem>! { get }
    var facts: UnsafePointer<Fact>! { get }
    var fact_count: UInt32 { get }
}

public enum SceneError: Error, Equatable, Sendable {
    case nullView
    case schemaMismatch(expected: Key64, actual: Key64)
    case nullSlab
    case misalignedSlab
    case invalidUtf8
    /// Table `index` is malformed, its slot is `>= 128`, or an earlier table took its slot.
    case invalidTable(index: Int)
    /// A dirty or moved index is `>= node_capacity`.
    case nodeIndexOutOfRange
    /// Scroll-offset node ids or dirty resource ids are not strictly ascending.
    case unsortedIds
    /// Paragraph mapping, span range, run partition, UTF-8 boundary, or font-family slice is invalid.
    case invalidParagraph
    /// A published table command's payload span exceeds `command_bytes_len`.
    case invalidCommand
    /// An `NveOverlayItem` entry has an invalid/dead/stale/duplicate node id, non-finite rect, layer, flags, or pad.
    case invalidOverlay
    /// The `facts` table is rejected by the generated `SceneFacts.resolve`.
    case invalidSceneFact(SceneFactError)
    /// An overlay item is not hoisted, or the close target / topmost modal is no open overlay.
    case invalidTopLayerState
}

/// Node identity (Rust `nve_store::NodeId`): `index: 24 | generation: 8`; raw `0` is the null node.
public struct NodeId: Hashable, Sendable, CustomStringConvertible {
    public static let indexBits: UInt32 = 24
    public static let maxIndex: UInt32 = (1 << indexBits) - 1
    public static let null = NodeId(raw: 0)
    /// Root of every surface (index 1, generation 0).
    public static let root = NodeId(raw: 1)

    public let raw: UInt32

    public init(raw: UInt32) { self.raw = raw }

    /// `index` is masked to 24 bits exactly like Rust `NodeId::new`.
    public init(index: UInt32, generation: UInt8) {
        raw = UInt32(generation) << Self.indexBits | (index & Self.maxIndex)
    }

    /// Slot index into `rows` / `rects` / dense table rows.
    public var index: Int { Int(raw & Self.maxIndex) }
    public var generation: UInt8 { UInt8(truncatingIfNeeded: raw >> Self.indexBits) }
    public var isNull: Bool { raw == 0 }
    public var description: String { "NodeId(\(index)v\(generation))" }
}

/// `NveNodeRow.flags` bit of an allocated live slot (`NVE_NODE_ROW_FLAG_LIVE`).
public let nodeRowFlagLive: UInt8 = 1 << 0
/// `NveNodeRow.flags` bit of an inline run/container inside a paragraph (`NVE_NODE_ROW_FLAG_INLINE`).
public let nodeRowFlagInline: UInt8 = 1 << 1
/// `NveParagraphSpan.flags`: text slice lives zero-copy in `text_slab`.
public let paragraphFlagStoreTextSlab: UInt8 = 1 << 0
/// Sentinel value in `node_to_paragraph` meaning the node is not a paragraph root.
public let paragraphNone: UInt32 = UInt32.max
/// `NveNodeRow.primary_slot` of a plain container (no realizing table).
public let primarySlotNone: UInt8 = 0xFF

public extension NodeRowABI {
    var isLive: Bool { flags & nodeRowFlagLive != 0 }
    var isInline: Bool { isLive && (flags & nodeRowFlagInline != 0) }
    var parentId: NodeId { NodeId(raw: parent) }

    /// `true` when table `slot` (`0..<128`) is attached to this node.
    func hasTable(slot: UInt8) -> Bool {
        guard slot < 128 else { return false }
        let bit = UInt32(1) << UInt32(slot & 31)
        switch slot >> 5 {
        case 0: return table_set.0 & bit != 0
        case 1: return table_set.1 & bit != 0
        case 2: return table_set.2 & bit != 0
        default: return table_set.3 & bit != 0
        }
    }
}

public struct SceneReader<View: SceneViewABI> {
    public let frameId: UInt64
    /// Bumped on every runtime scene reset: node / resource ids and caches of an earlier epoch are stale.
    public let sceneEpoch: UInt32
    /// `node_capacity` rows; slot 0 is the reserved null slot, live slots carry `nodeRowFlagLive`.
    public let rows: UnsafeBufferPointer<View.Row>
    /// `node_capacity` absolute layout boxes indexed by slot.
    public let rects: UnsafeBufferPointer<View.Rect>
    public let textSlab: UnsafeBufferPointer<UInt8>
    /// Raw child `NodeId`s (`NveNodeRow.child_off ..< child_off + child_len`).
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
    /// Compiled paragraph spans (`NveSceneView.paragraphs`).
    public let paragraphs: UnsafeBufferPointer<View.ParagraphSpan>
    /// Compiled text runs (`NveSceneView.paragraph_runs`).
    public let paragraphRuns: UnsafeBufferPointer<View.TextRun>
    /// Compiled multi-run paragraph UTF-8 text slab (`NveSceneView.paragraph_text`).
    public let paragraphText: UnsafeBufferPointer<UInt8>
    /// Imperative per-frame table commands (`NveSceneView.commands`).
    public let commands: UnsafeBufferPointer<View.TableCommand>
    /// Contiguous payload byte slab referenced by `commands` (`NveSceneView.command_bytes`).
    public let commandBytes: UnsafeBufferPointer<UInt8>
    /// Open top-layer overlays in back-to-front paint/hit-test order (`NveSceneView.overlays`).
    public let overlays: UnsafeBufferPointer<View.OverlayItem>
    /// The validated scene facts (`topLayerStates`, `closeTarget`, `topmostModal`; read node states via `topLayerState(for:)`).
    public let facts: SceneFacts

    /// Validates the view behind `pointer` (as filled by `scene_acquire`).
    public static func open(_ pointer: UnsafePointer<View>?, expectedSchema: Key64) throws(SceneError) -> Self {
        guard let pointer else { throw .nullView }
        return try open(pointer.pointee, expectedSchema: expectedSchema)
    }

    public static func open(_ v: View, expectedSchema: Key64) throws(SceneError) -> Self {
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
        let commands = try buffer(v.commands, v.command_count)
        let commandBytes = try buffer(v.command_bytes, v.command_bytes_len)
        let overlays = try buffer(v.overlays, v.overlay_count)
        _ = try buffer(v.facts, v.fact_count)
        guard Utf8.isValid(UnsafeRawBufferPointer(text)), Utf8.isValid(UnsafeRawBufferPointer(paragraphText)) else {
            throw .invalidUtf8
        }
        let outOfRange = { (index: UInt32) in index >= v.node_capacity }
        guard !dirty.contains(where: outOfRange), !moved.contains(where: outOfRange) else { throw .nodeIndexOutOfRange }
        guard strictlyAscending(scrolls, \.node_id), strictlyAscending(dirtyResources, \.self) else { throw .unsortedIds }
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
        for slot in nodeToParagraph where slot != paragraphNone {
            guard UInt64(slot) < UInt64(paragraphs.count) else { throw .invalidParagraph }
        }
        for span in paragraphs {
            let slab = (span.flags & paragraphFlagStoreTextSlab) != 0 ? text : paragraphText
            guard let (tStart, tEnd) = Self.range(span.text_off, span.text_len, within: slab.count),
                  Self.isBoundary(tStart, in: slab), Self.isBoundary(tEnd, in: slab),
                  let (rStart, rEnd) = Self.range(span.run_off, span.run_len, within: paragraphRuns.count)
            else { throw .invalidParagraph }
            if span.text_len == 0 && span.run_len > 0 { throw .invalidParagraph }
            var cursor: UInt32 = 0
            for idx in rStart..<rEnd {
                let run = paragraphRuns[idx]
                guard run.text_off == cursor, run.text_len <= span.text_len - cursor else { throw .invalidParagraph }
                cursor += run.text_len
                guard Self.isBoundary(tStart + Int(cursor), in: slab),
                      let (ffStart, ffEnd) = Self.range(run.font_family_off, run.font_family_len, within: text.count),
                      Self.isBoundary(ffStart, in: text), Self.isBoundary(ffEnd, in: text)
                else { throw .invalidParagraph }
            }
            guard cursor == span.text_len else { throw .invalidParagraph }
        }
        for cmd in commands {
            guard Self.range(cmd.payload_off, cmd.payload_len, within: commandBytes.count) != nil else {
                throw .invalidCommand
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
            guard UInt32(ov.layer) <= nveOverlayLayerMax, ov._pad == 0, UInt32(ov.flags) & ~nveOverlayFlagMask == 0
            else { throw .invalidOverlay }
            guard UInt32(facts.topLayerStatesAt(UInt32(idx))) == nveTopLayerStateHoisted else { throw .invalidTopLayerState }
        }
        // The close target and the topmost modal are open overlays (liveness checked by resolve).
        for root in [facts.closeTarget, facts.topmostModal] where root != 0 {
            guard UInt32(facts.topLayerStatesAt(UInt32(NodeId(raw: root).index))) == nveTopLayerStateHoisted else {
                throw .invalidTopLayerState
            }
        }
        guard TopLayerPolicy.idsUnique(overlays) else { throw .invalidOverlay }
        return Self(
            frameId: v.frame_id, sceneEpoch: v.scene_epoch, rows: rows, rects: rects, textSlab: text,
            childrenSlab: children, dirtyIndices: dirty, movedIndices: moved, removedIds: removed, tables: tables,
            scrollOffsets: scrolls, dirtyResources: dirtyResources, nodeToParagraph: nodeToParagraph,
            paragraphs: paragraphs, paragraphRuns: paragraphRuns, paragraphText: paragraphText,
            commands: commands, commandBytes: commandBytes, overlays: overlays, facts: facts)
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

    public func paragraphTextBytes(for span: View.ParagraphSpan) -> UnsafeBufferPointer<UInt8>? {
        let slab = (span.flags & paragraphFlagStoreTextSlab) != 0 ? textSlab : paragraphText
        guard let (start, end) = Self.range(span.text_off, span.text_len, within: slab.count) else { return nil }
        return UnsafeBufferPointer(rebasing: slab[start..<end])
    }

    public func paragraphTextString(for span: View.ParagraphSpan) -> String? {
        paragraphTextBytes(for: span).map { String(decoding: $0, as: UTF8.self) }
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

    public func runFontFamily(for run: View.TextRun) -> String? {
        run.font_family_len == 0 ? "" : text(offset: run.font_family_off, len: run.font_family_len)
    }

    public func commandPayload(for cmd: View.TableCommand) -> UnsafeBufferPointer<UInt8>? {
        guard let (start, end) = Self.range(cmd.payload_off, cmd.payload_len, within: commandBytes.count) else {
            return nil
        }
        return UnsafeBufferPointer(rebasing: commandBytes[start..<end])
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

    /// Text of a `Str` field span (e.g. `nve.text.text`).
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
    /// `field` in an `#[nve_table(inherited)]` table (e.g. `NveTables.Typography`). Non-inheriting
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

    /// Single-pass zero-allocation ancestor walk for an `#[nve_table(inherited)]` table starting at
    /// `index`. Calls `visit(row, freshExplicitMask)` for each ancestor carrying a row with at
    /// least one previously unresolved explicit bit (word 0), so a host resolves all inherited
    /// fields (such as `NveTables.Typography`) in one traversal. Bits in `noInheritMask`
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
