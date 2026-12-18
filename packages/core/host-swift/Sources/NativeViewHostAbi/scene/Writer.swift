import CNvAbi
import Foundation
import NativeViewHost

/// Builds a scene in host memory with the layout `libnv_runtime` publishes: node rows, layout
/// rects, the children / text slabs, word-table rows written through generated `FieldSpec`s, flat
/// resources and the node facts. `publish()` freezes it into a `PublishedScene` (`NvSceneView`), so
/// a host without a runtime (a showcase app, a test double) renders through the same scene path.
open class SceneWriter {
    /// One word table: `words` words per row; a sparse table lists each row's owner node.
    public struct Table {
        public let key: Key64
        public let slot: UInt32
        public let words: Int
        public let sparse: Bool
        public var rows: [UInt32] = []
        public var owners: [UInt32] = []

        public init(key: Key64, slot: UInt32, words: Int, sparse: Bool) {
            self.key = key
            self.slot = slot
            self.words = words
            self.sparse = sparse
        }
    }

    public var rows: [NvNodeRow] = [NvNodeRow()]
    public var rects: [NvLayoutRect] = [NvLayoutRect()]
    public var children: [UInt32] = []
    public var textSlab: [UInt8] = []
    public var tables: [Table] = []
    /// Flat resource payloads by id (`resource_payload`), pinned per published frame.
    public var resources: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    public var dirtyResources: [UInt32] = []
    /// The `box_kinds` fact by node slot (`NV_BOX_KIND_BOX` when absent).
    public var boxKinds: [Int: UInt8] = [:]
    /// The `layout_direction` fact by node slot (LTR when absent).
    public var layoutDirections: [Int: UInt8] = [:]
    /// Raw node ids the `focusable` fact marks.
    public var focusable: Set<UInt32> = []
    public var frameId: UInt64 = 1
    public var sceneEpoch: UInt32 = 1

    public init() {}

    /// Drops every node, table row, string and node fact; keeps resources and the frame counters.
    public func clearNodes() {
        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        textSlab = []
        tables = []
        boxKinds = [:]
        layoutDirections = [:]
        focusable = []
    }

    /// Advances `frameId` (never 0), so the next acquire publishes a new frame.
    public func nextFrame() {
        frameId &+= 1
        if frameId == 0 { frameId = 1 }
    }

    /// Appends `s` to the text slab.
    public func intern(_ s: String) -> StrSpan {
        let bytes = Array(s.utf8)
        let span = StrSpan(offset: UInt32(textSlab.count), len: UInt32(bytes.count))
        textSlab.append(contentsOf: bytes)
        return span
    }

    /// Adds a live node at the next slot.
    @discardableResult
    public func addNode(parent: NodeId = .null, rect: CGRect) -> NodeId {
        var r = NvNodeRow()
        r.parent = parent.raw
        r.primary_slot = 0xFF
        r.flags = 1
        rows.append(r)
        rects.append(NvLayoutRect(
            x: Float(rect.minX), y: Float(rect.minY),
            width: Float(rect.width), height: Float(rect.height)
        ))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    public func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    public func setDisplayNone(_ id: NodeId, _ hidden: Bool = true) {
        if hidden {
            boxKinds[id.index] = UInt8(nvBoxKindNone)
        } else {
            boxKinds.removeValue(forKey: id.index)
        }
    }

    public func setLayoutDirection(_ id: NodeId, _ dir: UInt8) {
        layoutDirections[id.index] = dir
    }

    /// Writes `id`'s row of table `key` (created on first use): `body` edits a copy of `defaults`.
    /// A dense table zero-fills rows of unattached nodes, like the runtime; `primary` makes the
    /// table the node's primary slot.
    public func edit(
        _ key: Key64,
        words: Int,
        sparse: Bool,
        defaults: [UInt32],
        _ id: NodeId,
        primary: Bool = false,
        _ body: (inout [UInt32]) -> Void
    ) {
        let ti = tables.firstIndex(where: { $0.key == key }) ?? {
            tables.append(Table(key: key, slot: UInt32(tables.count), words: words, sparse: sparse))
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

    /// Writes `id`'s `nv.visual` row.
    public func visual(_ id: NodeId, _ body: (inout [UInt32]) -> Void) {
        edit(
            NvTables.Visual.key, words: NvTables.Visual.words, sparse: !NvTables.Visual.dense,
            defaults: NvTables.Visual.defaults, id, body
        )
    }

    /// Encodes `v` into field `f` of `row` the way the runtime's table writer does.
    public static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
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

    /// Writes a two-word little-endian `i64` field.
    public static func putI64(_ row: inout [UInt32], _ f: FieldSpec, _ v: Int64) {
        let u = UInt64(bitPattern: v)
        row[Int(f.word)] = UInt32(truncatingIfNeeded: u)
        row[Int(f.word) + 1] = UInt32(truncatingIfNeeded: u >> 32)
    }

    /// Writes a two-word `{offset, len}` text-slab string field.
    public static func putStr(_ row: inout [UInt32], _ f: FieldSpec, _ span: StrSpan) {
        row[Int(f.word)] = span.offset
        row[Int(f.word) + 1] = span.len
    }

    /// Freezes the current scene into an immutable published frame.
    open func publish() -> PublishedScene {
        PublishedScene(self)
    }
}
