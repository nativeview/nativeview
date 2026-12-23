import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
@testable import NativeViewWatchOS

private let pageLen = Int(nvRowIndexPageLen)

/// Builds a published runtime scene in Swift memory: node rows / rects / slabs plus word-table
/// rows written through the generated `NvTables` field specs.
struct SceneBuilder {
    struct Table {
        let key: Key64
        let slot: UInt32
        let words: Int
        let sparse: Bool
        var rows: [UInt32] = []
        var owners: [UInt32] = []
    }

    var rows: [NvNodeRow] = [NvNodeRow()]
    var rects: [NvLayoutRect] = [NvLayoutRect()]
    var text: [UInt8] = []
    var children: [UInt32] = []
    var tables: [Table] = []
    var nodeToParagraph: [UInt32] = [UInt32.max]
    var paragraphs: [NvParagraphSpan] = []
    var paragraphRuns: [NvTextRun] = []
    var paragraphText: [UInt8] = []
    var overlays: [NvOverlayItem] = []
    /// The `box_kinds` scene fact by node slot (`NV_BOX_KIND_BOX` when absent): the runtime's
    /// effective display, which hosts read instead of the raw `nv.layout.display` row.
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
        overlays.append(NvOverlayItem(
            node_id: id.raw,
            x: Float(rect.minX), y: Float(rect.minY),
            width: Float(rect.width), height: Float(rect.height),
            flags: flags, layer: layer, placement: 0, backdrop_color: backdropColor, anchor_node_id: anchor.raw
        ))
    }

    /// The `top_layer_states` scene fact like the runtime publishes: every overlay item's slot hoisted.
    func topLayerStates() -> [UInt8] {
        var states = [UInt8](repeating: UInt8(NV_TOP_LAYER_STATE_NONE), count: rows.count)
        for ov in overlays { states[NodeId(raw: ov.node_id).index] = UInt8(NV_TOP_LAYER_STATE_HOISTED) }
        return states
    }

    /// The `topmost_modal` / `close_target` facts like the runtime publishes them
    /// (`LaidOutScene::close_request_target`): front to back, the first modal or `CLOSE_ON_ESCAPE`
    /// overlay owns the close request and closes only with `CLOSE_ON_ESCAPE`.
    func topLayerFacts() -> (topmostModal: UInt32, closeTarget: UInt32) {
        let isModal = { (ov: NvOverlayItem) in UInt32(ov.flags) & UInt32(NV_OVERLAY_FLAG_MODAL) != 0 }
        let escapes = { (ov: NvOverlayItem) in UInt32(ov.flags) & UInt32(NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE) != 0 }
        let owner = overlays.last { isModal($0) || escapes($0) }
        return (overlays.last(where: isModal)?.node_id ?? 0, owner.flatMap { escapes($0) ? $0.node_id : nil } ?? 0)
    }

    /// Adds a live node at the next slot and returns its id.
    @discardableResult
    mutating func node(parent: NodeId = .null, rect: CGRect = .zero, generation: UInt8 = 0) -> NodeId {
        var row = NvNodeRow()
        row.parent = parent.raw
        row.generation = generation
        row.primary_slot = 0xFF
        row.flags = 1
        rows.append(row)
        rects.append(NvLayoutRect(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height)))
        nodeToParagraph.append(UInt32.max)
        return NodeId(index: UInt32(rows.count - 1), generation: generation)
    }

    mutating func setParagraph(
        _ id: NodeId,
        text str: String,
        runs: [NvTextRun],
        align: UInt8 = UInt8(NV_TEXT_ALIGN_START),
        baseDirection: UInt8 = UInt8(NV_BASE_DIR_AUTO),
        maxLines: UInt32 = 0,
        fullText: String? = nil
    ) {
        let pIdx = UInt32(paragraphs.count)
        let textOff = UInt32(paragraphText.count)
        let utf8 = Array(str.utf8)
        paragraphText.append(contentsOf: utf8)
        // `fullText` makes the paragraph a `text-overflow` cut of that logical text.
        let full = fullText.map { Array($0.utf8) } ?? utf8
        let fullOff = fullText == nil ? textOff : UInt32(paragraphText.count)
        if fullText != nil { paragraphText.append(contentsOf: full) }
        let runOff = UInt32(paragraphRuns.count)
        paragraphRuns.append(contentsOf: runs)
        var span = NvParagraphSpan()
        span.owner_node_id = id.raw
        span.text_off = textOff
        span.text_len = UInt32(utf8.count)
        span.full_text_off = fullOff
        span.full_text_len = UInt32(full.count)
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
        edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, id, body)
    }

    mutating func text(_ id: NodeId, _ s: String) {
        let span = str(s)
        edit(NvTables.Text.key, words: NvTables.Text.words, sparse: true, defaults: NvTables.Text.defaults, id) {
            Self.put(&$0, NvTables.Text.text, span)
        }
    }

    mutating func typography(_ id: NodeId, _ body: (inout [UInt32]) -> Void) {
        edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, id, body)
    }

    mutating func sparse(_ key: Key64, words: Int, defaults: [UInt32], _ id: NodeId, primary: Bool = false, _ body: (inout [UInt32]) -> Void = { _ in }) {
        edit(key, words: words, sparse: true, defaults: defaults, id, primary: primary, body)
    }
}
