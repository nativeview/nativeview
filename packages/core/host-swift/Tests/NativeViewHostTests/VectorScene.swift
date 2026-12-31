import CNvHostTestABI
@testable import NativeViewHost

/// A published scene in C memory for generated vectors: nodes in slots `1...` of generation 0, sparse tables, and scene facts.
/// It lives as long as this object.
final class VectorScene {
    private static let schema = Key64(0x5EA1)
    private let capacity: Int
    private let rows: UnsafeMutableBufferPointer<NvTestNodeRow>
    private let rects: UnsafeMutableBufferPointer<NvTestLayoutRect>
    private let kids: UnsafeMutableBufferPointer<UInt32>
    private let overlays: UnsafeMutableBufferPointer<NvTestOverlayItem>
    private let views: UnsafeMutableBufferPointer<NvTestTableView>
    private let words: [UnsafeMutableBufferPointer<UInt32>]
    let facts: SceneFactsTable<NvTestSceneFact>

    /// `parents` is the parent of each slot (0: none), and children are in document order. `hoisted` slots are in the top layer.
    init(parents: [UInt32], hoisted: [Int] = [], tables shapes: [(key: Key64, words: Int, defaults: [UInt32])]) {
        capacity = parents.count + 1
        rows = .allocate(capacity: capacity)
        rows.initialize(repeating: NvTestNodeRow())
        rects = .allocate(capacity: capacity)
        rects.initialize(repeating: NvTestLayoutRect())
        kids = .allocate(capacity: capacity)
        kids.initialize(repeating: 0)
        facts = testFacts(nodeCapacity: capacity)
        let nodes = capacity
        words = shapes.map { shape in
            let buffer = UnsafeMutableBufferPointer<UInt32>.allocate(capacity: nodes * shape.words)
            for i in buffer.indices { buffer.initializeElement(at: i, to: shape.defaults[i % shape.words]) }
            return buffer
        }
        views = .allocate(capacity: shapes.count)
        for (slot, shape) in shapes.enumerated() {
            var view = NvTestTableView()
            view.key_lo = UInt32(truncatingIfNeeded: shape.key.value)
            view.key_hi = UInt32(truncatingIfNeeded: shape.key.value >> 32)
            view.slot = UInt32(slot)
            view.words = UInt32(shape.words)
            view.row_count = UInt32(nodes)
            view.rows = UnsafePointer(words[slot].baseAddress)
            views.initializeElement(at: slot, to: view)
        }
        overlays = .allocate(capacity: hoisted.count)
        for (at, slot) in hoisted.enumerated() {
            var overlay = NvTestOverlayItem()
            overlay.node_id = UInt32(slot)
            overlay.layer = UInt8(nvOverlayLayerHint)
            overlays.initializeElement(at: at, to: overlay)
        }
        var used = 0
        for (at, parent) in parents.enumerated() {
            let slot = at + 1
            let own = parents.indices.filter { parents[$0] == UInt32(slot) }
            for (k, child) in own.enumerated() { kids[used + k] = UInt32(child + 1) }
            rows[slot].flags = UInt8(nvNodeRowFlagLive)
            rows[slot].primary_slot = UInt8(nvPrimarySlotNone)
            rows[slot].parent = parent
            rows[slot].child_off = UInt32(used)
            rows[slot].child_len = UInt32(own.count)
            used += own.count
            facts.topLayerStates[slot] = UInt8(hoisted.contains(slot) ? nvTopLayerStateHoisted : nvTopLayerStateNone)
        }
    }

    deinit {
        rows.deallocate()
        rects.deallocate()
        kids.deallocate()
        overlays.deallocate()
        views.deallocate()
        words.forEach { $0.deallocate() }
    }

    func setRect(_ slot: Int, _ x: Float, _ y: Float, _ width: Float, _ height: Float) {
        rects[slot] = NvTestLayoutRect(x: x, y: y, width: width, height: height)
    }

    /// Writes `value` (never an optional one) and gives the node a row of the table.
    func set(_ table: Int, _ slot: Int, _ field: FieldSpec, _ value: UInt32) {
        let at = slot * (words[table].count / capacity) + Int(field.word)
        let mask: UInt32 = field.bits >= 32 ? .max : (1 << UInt32(field.bits)) - 1
        words[table][at] = (words[table][at] & ~(mask << UInt32(field.shift))) | ((value & mask) << UInt32(field.shift))
        rows[slot].table_set.0 |= 1 << UInt32(table)
    }

    func open() throws -> SceneReader<NvTestSceneView> {
        var view = NvTestSceneView()
        view.schema_hash = Self.schema.value
        view.frame_id = 1
        view.node_capacity = UInt32(capacity)
        view.children_slab_len = UInt32(kids.count)
        view.table_count = UInt32(views.count)
        view.overlay_count = UInt32(overlays.count)
        view.rows = UnsafePointer(rows.baseAddress)
        view.rects = UnsafePointer(rects.baseAddress)
        view.children_slab = UnsafePointer(kids.baseAddress)
        view.tables = UnsafePointer(views.baseAddress)
        view.overlays = overlays.isEmpty ? nil : UnsafePointer(overlays.baseAddress)
        view.bind(facts)
        return try SceneReader.open(view, expectedSchema: Self.schema)
    }
}
