import CNveAbi
import Foundation
import NveHost
import NveImageApple
import NveSvgApple
import NveWidgetsProviderApple

/// Real `CNveAbi.NveSceneView` scene builder for Swift 6 lowering and rendering tests.
///
/// Builds bit-exact C ABI slabs validated through `SceneReader<NveSceneView>.open(...)` with
/// `NVE_RUNTIME_SCHEMA_HASH`, exercising the exact same wire structures published by Rust
/// `WidgetScenePublisher`.
internal final class TestWidgetSceneBuilder {
    private struct TableData {
        let key: Key64
        let slot: UInt32
        let words: Int
        let dense: Bool
        var rows: [UInt32]
        var owners: [UInt32]
        var pageMap: [Int: Int]
    }

    private var nodeRows: [NveNodeRow]
    private var childrenByNode: [[UInt32]]
    private var textBytes: [UInt8] = []
    private var tables: [TableData] = []
    private var tableIndexByKey: [UInt64: Int] = [:]
    private var resources: [UInt32: (kind: Key64, bytes: [UInt8])] = [:]
    private var nextResourceId: UInt32 = 1

    init() {
        // Slot 0 = null sentinel, Slot 1 = NodeId.root.
        self.nodeRows = [NveNodeRow(), NveNodeRow()]
        self.childrenByNode = [[], []]
        self.nodeRows[1].flags = nodeRowFlagLive
        self.nodeRows[1].primary_slot = primarySlotNone
    }

    var rootNode: Int { 1 }

    @discardableResult
    func addChild(to parent: Int) -> Int {
        let idx = nodeRows.count
        var row = NveNodeRow()
        row.flags = nodeRowFlagLive
        row.parent = NodeId(index: UInt32(parent), generation: 0).raw
        row.primary_slot = primarySlotNone
        nodeRows.append(row)
        childrenByNode.append([])
        childrenByNode[parent].append(NodeId(index: UInt32(idx), generation: 0).raw)
        return idx
    }

    func internText(_ string: String) -> StrSpan {
        let offset = UInt32(textBytes.count)
        let utf8 = Array(string.utf8)
        textBytes.append(contentsOf: utf8)
        return StrSpan(offset: offset, len: UInt32(utf8.count))
    }

    @discardableResult
    func addResource(kind: Key64, bytes: [UInt8]) -> UInt32 {
        let id = nextResourceId
        nextResourceId += 1
        resources[id] = (kind, bytes)
        return id
    }

    @discardableResult
    func addImageUrlResource(_ url: String) -> UInt32 {
        let utf8 = Array(url.utf8)
        let padded = ((utf8.count + 3) / 4) * 4
        var bytes = [UInt8](repeating: 0, count: 8 + padded)
        // tag = 0 (Url), byte_len = utf8.count
        let lenLe = UInt32(utf8.count).littleEndian
        withUnsafeBytes(of: lenLe) { src in
            for i in 0..<4 { bytes[4 + i] = src[i] }
        }
        for i in 0..<utf8.count { bytes[8 + i] = utf8[i] }
        return addResource(kind: NveImageTables.Image.srcResourceKind, bytes: bytes)
    }

    @discardableResult
    func addInlineRasterImageResource(_ rawBytes: [UInt8]) -> UInt32 {
        let padded = ((rawBytes.count + 3) / 4) * 4
        var bytes = [UInt8](repeating: 0, count: 8 + padded)
        let tagLe = UInt32(1).littleEndian
        let lenLe = UInt32(rawBytes.count).littleEndian
        withUnsafeBytes(of: tagLe) { for i in 0..<4 { bytes[i] = $0[i] } }
        withUnsafeBytes(of: lenLe) { for i in 0..<4 { bytes[4 + i] = $0[i] } }
        for i in 0..<rawBytes.count { bytes[8 + i] = rawBytes[i] }
        return addResource(kind: NveImageTables.Image.srcResourceKind, bytes: bytes)
    }

    @discardableResult
    func addActionPayloadResource(_ payload: [UInt8]) -> UInt32 {
        let encoded = NveWidgetActionPayloadCodec.encodeCanonicalBytes(payload) ?? []
        return addResource(kind: NveWidgetsTables.WidgetAction.payloadResourceKind, bytes: encoded)
    }

    @discardableResult
    func addSampleSvgResource(fill: Rgba = Rgba(r: 20, g: 120, b: 240, a: 255)) -> UInt32 {
        let ops: [UInt32] = [
            NveSvgPictureOpcode.moveTo.rawValue, Float(2).bitPattern, Float(2).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(22).bitPattern, Float(2).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(22).bitPattern, Float(22).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(2).bitPattern, Float(22).bitPattern,
            NveSvgPictureOpcode.close.rawValue,
            NveSvgPictureOpcode.paintPath.rawValue,
            NveSvgModel.paintFillFlag,
            fill.packed,
            0,
            Float(0).bitPattern,
        ]
        var body: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern,
            Float(24).bitPattern, Float(24).bitPattern,
        ]
        body.append(contentsOf: ops)
        var hasher = Xxh64Hasher(seed: 0)
        for w in body { hasher.update(u32: w) }
        let digest = hasher.digest()
        var words: [UInt32] = [6, UInt32(truncatingIfNeeded: digest), UInt32(truncatingIfNeeded: digest >> 32)]
        words.append(contentsOf: body)
        var bytes: [UInt8] = []
        bytes.reserveCapacity(words.count * 4)
        for w in words {
            withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) }
        }
        return addResource(kind: NveSvgTables.Svg.pictureResourceKind, bytes: bytes)
    }

    /// Writes a sparse table row for `node`, starting from `defaults` and applying field mutations.
    func setRow(
        node: Int,
        key: Key64,
        words: Int,
        defaults: [UInt32],
        mutate: (inout [UInt32]) -> Void
    ) {
        let tIdx: Int
        if let existing = tableIndexByKey[key.value] {
            tIdx = existing
        } else {
            let slot = UInt32(tables.count)
            tIdx = tables.count
            tableIndexByKey[key.value] = tIdx
            tables.append(TableData(
                key: key,
                slot: slot,
                words: words,
                dense: false,
                rows: [],
                owners: [],
                pageMap: [:]
            ))
        }

        let slot = tables[tIdx].slot
        attachTableBit(node: node, slot: UInt8(slot))

        var rowWords: [UInt32]
        if let existingRow = tables[tIdx].pageMap[node] {
            let base = existingRow * words
            rowWords = Array(tables[tIdx].rows[base..<(base + words)])
            mutate(&rowWords)
            for i in 0..<words { tables[tIdx].rows[base + i] = rowWords[i] }
        } else {
            rowWords = defaults
            mutate(&rowWords)
            let rowIdx = tables[tIdx].owners.count
            tables[tIdx].owners.append(NodeId(index: UInt32(node), generation: 0).raw)
            tables[tIdx].rows.append(contentsOf: rowWords)
            tables[tIdx].pageMap[node] = rowIdx
        }
    }

    private func attachTableBit(node: Int, slot: UInt8) {
        let bit = UInt32(1) << UInt32(slot & 31)
        switch slot >> 5 {
        case 0: nodeRows[node].table_set.0 |= bit
        case 1: nodeRows[node].table_set.1 |= bit
        case 2: nodeRows[node].table_set.2 |= bit
        default: nodeRows[node].table_set.3 |= bit
        }
    }

    // MARK: - Field Encoding Helpers

    static func encodePoints(_ value: Float) -> UInt32 {
        value.bitPattern & ~3
    }

    static func setField(_ row: inout [UInt32], _ spec: FieldSpec, raw: UInt32) {
        let mask: UInt32 = spec.bits >= 32 ? UInt32.max : ((UInt32(1) << UInt32(spec.bits)) - 1)
        let shiftedMask = mask << UInt32(spec.shift)
        row[Int(spec.word)] = (row[Int(spec.word)] & ~shiftedMask) | ((raw & mask) << UInt32(spec.shift))
        if spec.explicitBit < 32 {
            row[0] |= spec.explicitMask
        }
    }

    static func setWideOpt(_ row: inout [UInt32], _ spec: FieldSpec, value: UInt32) {
        setField(&row, spec, raw: 1)
        row[Int(spec.valWord)] = value
    }

    static func setStr(_ row: inout [UInt32], _ spec: FieldSpec, span: StrSpan) {
        row[Int(spec.word)] = span.offset
        row[Int(spec.word) + 1] = span.len
        if spec.explicitBit < 32 {
            row[0] |= spec.explicitMask
        }
    }

    static func setU64(_ row: inout [UInt32], _ spec: FieldSpec, value: UInt64) {
        row[Int(spec.word)] = UInt32(truncatingIfNeeded: value)
        row[Int(spec.word) + 1] = UInt32(truncatingIfNeeded: value >> 32)
    }

    static func setI64(_ row: inout [UInt32], _ spec: FieldSpec, value: Int64) {
        setU64(&row, spec, value: UInt64(bitPattern: value))
    }

    // MARK: - Build Validated SceneReader<NveSceneView>

    func withSceneReader<R>(_ body: (SceneReader<NveSceneView>, NveWidgetResourceLookup) throws -> R) throws -> R {
        var rowsCopy = nodeRows
        var childrenSlab: [UInt32] = []
        for idx in 0..<rowsCopy.count {
            let kids = childrenByNode[idx]
            rowsCopy[idx].child_off = UInt32(childrenSlab.count)
            rowsCopy[idx].child_len = UInt32(kids.count)
            childrenSlab.append(contentsOf: kids)
        }
        let rects = [NveLayoutRect](repeating: NveLayoutRect(), count: rowsCopy.count)
        let facts = SceneFactsTable<NveSceneFact>(nodeCapacity: rowsCopy.count) {
            NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }

        // Build per-table sparse row index buffers (1 page covers up to 256 nodes).
        let pageLen = Int(nveRowIndexPageLen)
        let dirBufs: [[UInt32]] = tables.map { _ in [0] }
        let pageBufs: [[UInt32]] = tables.map { t in
            var p = [UInt32](repeating: 0, count: pageLen)
            for (nodeIdx, rowIdx) in t.pageMap where nodeIdx < pageLen {
                p[nodeIdx] = UInt32(rowIdx + 1)
            }
            return p
        }

        // Pin all table buffers into raw heap allocations for the duration of `body`.
        var pinnedTables: [NveTableView] = []
        var allocations: [UnsafeMutableRawPointer] = []
        defer {
            for ptr in allocations { ptr.deallocate() }
        }
        func pinU32(_ arr: [UInt32]) -> UnsafePointer<UInt32>? {
            guard !arr.isEmpty else { return nil }
            let buf = UnsafeMutablePointer<UInt32>.allocate(capacity: arr.count)
            for i in 0..<arr.count { buf[i] = arr[i] }
            allocations.append(UnsafeMutableRawPointer(buf))
            return UnsafePointer(buf)
        }

        for i in 0..<tables.count {
            let t = tables[i]
            pinnedTables.append(NveTableView(
                key_lo: t.key.lo,
                key_hi: t.key.hi,
                slot: t.slot,
                words: UInt32(t.words),
                row_count: UInt32(t.owners.count),
                dirty_count: 0,
                detached_count: 0,
                row_index_dir_len: UInt32(dirBufs[i].count),
                row_index_page_count: 1,
                _pad0: 0,
                rows: pinU32(t.rows),
                owners: pinU32(t.owners),
                dirty_owners: nil,
                detached_owners: nil,
                row_index_dir: pinU32(dirBufs[i]),
                row_index_pages: pinU32(pageBufs[i])
            ))
        }

        let resourceMap = resources
        let lookup = NveWidgetResourceLookup { rid, expectedKind, visitor in
            guard let entry = resourceMap[rid] else { return false }
            if let expectedKind, entry.kind != expectedKind { return false }
            entry.bytes.withUnsafeBytes { raw in
                visitor(entry.kind, raw)
            }
            return true
        }

        return try rowsCopy.withUnsafeBufferPointer { rp in
            try rects.withUnsafeBufferPointer { rcp in
                try textBytes.withUnsafeBufferPointer { tp in
                    try childrenSlab.withUnsafeBufferPointer { cp in
                        try pinnedTables.withUnsafeBufferPointer { tvp in
                            var view = NveSceneView()
                            view.schema_hash = NVE_RUNTIME_SCHEMA_HASH
                            view.frame_id = 1
                            view.node_capacity = UInt32(rowsCopy.count)
                            view.text_slab_len = UInt32(textBytes.count)
                            view.children_slab_len = UInt32(childrenSlab.count)
                            view.table_count = UInt32(pinnedTables.count)
                            view.scene_epoch = 1
                            view.rows = rp.baseAddress
                            view.rects = rcp.baseAddress
                            view.text_slab = textBytes.isEmpty ? nil : tp.baseAddress
                            view.children_slab = childrenSlab.isEmpty ? nil : cp.baseAddress
                            view.tables = pinnedTables.isEmpty ? nil : tvp.baseAddress
                            view.facts = UnsafePointer(facts.entries.baseAddress)
                            view.fact_count = facts.count
                            let reader = try SceneReader<NveSceneView>.open(
                                view,
                                expectedSchema: Key64(NVE_RUNTIME_SCHEMA_HASH)
                            )
                            return try body(reader, lookup)
                        }
                    }
                }
            }
        }
    }
}
