import CNvHostTestABI
import XCTest
@testable import NativeViewHost

/// The generated vectors of the Rust reference ([INV:scroll-snap-conformance]) over a published scene, and paging.
final class ScrollSnapTests: XCTestCase {
    func testVectorsOfTheReference() throws {
        XCTAssertFalse(scrollSnapVectors.isEmpty)
        for vector in scrollSnapVectors {
            let scene = SnapScene(vector)
            let reader = try scene.open()
            let tables = scene.tables(of: reader)
            let container = Int(vector.container)
            var items: [UInt32] = []
            nvForEachSnapItem(
                reader, layout: tables.layout, visual: tables.visual, scroll: tables.scroll, container: container
            ) { index, align, stop, item in
                XCTAssertEqual(Int(item), items.count, vector.name)
                XCTAssertEqual(align.rawValue, vector.nodes[index - 1].align, vector.name)
                XCTAssertEqual(stop.rawValue, vector.nodes[index - 1].stop, vector.name)
                items.append(UInt32(index))
            }
            XCTAssertEqual(items, vector.items, vector.name)
            for fling in vector.flings {
                func along(_ v: Float) -> (x: Float, y: Float) { fling.isHorizontal ? (v, 0) : (0, v) }
                let rest = nvResolveSceneScrollSnap(
                    reader, layout: tables.layout, visual: tables.visual, scroll: tables.scroll, container: container,
                    content: (vector.contentWidth, vector.contentHeight),
                    current: along(fling.current), projected: along(fling.projected)
                )
                let what = "\(vector.name): \(fling.current) -> \(fling.projected)"
                XCTAssertEqual(fling.isHorizontal ? rest.x : rest.y, fling.offset, accuracy: 0.01, what)
                XCTAssertEqual(Int32(rest.itemIndexPlusOne) - 1, fling.item, what)
            }
        }
    }

    /// Paging keeps the negative offsets of a right-to-left container: `[-400, 0]` settles at -200, not 0.
    func testPagesRightToLeft() {
        let page = NvPagingSnapTarget.resolve(
            axes: .horizontal, x: -180, y: 0, viewportW: 200, viewportH: 100, contentW: 600, contentH: 100, isRtl: true
        )
        XCTAssertEqual(page, NvPagingSnapTarget(x: -200, y: 0))
    }
}

/// The scene of one vector in C memory, which lives as long as this object.
private final class SnapScene {
    private static let schema = Key64(0x5EA1)
    private let capacity: Int
    private let rows: UnsafeMutableBufferPointer<NvTestNodeRow>
    private let rects: UnsafeMutableBufferPointer<NvTestLayoutRect>
    private let kids: UnsafeMutableBufferPointer<UInt32>
    private let overlays: UnsafeMutableBufferPointer<NvTestOverlayItem>
    private let views: UnsafeMutableBufferPointer<NvTestTableView>
    private let words: [UnsafeMutableBufferPointer<UInt32>]
    private let facts: SceneFactsTable<NvTestSceneFact>

    init(_ v: ScrollSnapVector) {
        capacity = v.nodes.count + 1
        rows = .allocate(capacity: capacity)
        rows.initialize(repeating: NvTestNodeRow())
        rects = .allocate(capacity: capacity)
        rects.initialize(repeating: NvTestLayoutRect())
        kids = .allocate(capacity: capacity)
        kids.initialize(repeating: 0)
        facts = testFacts(nodeCapacity: capacity)
        let shapes: [(key: Key64, words: Int, defaults: [UInt32])] = [
            (NvTables.Layout.key, Int(NvTables.Layout.words), NvTables.Layout.defaults),
            (NvTables.Visual.key, Int(NvTables.Visual.words), NvTables.Visual.defaults),
            (NvTables.Scroll.key, Int(NvTables.Scroll.words), NvTables.Scroll.defaults),
        ]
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
        let hoisted = v.nodes.indices.filter { v.nodes[$0].isTopLayer }.map { $0 + 1 }
        overlays = .allocate(capacity: hoisted.count)
        for (at, slot) in hoisted.enumerated() {
            var overlay = NvTestOverlayItem()
            overlay.node_id = UInt32(slot)
            overlay.layer = UInt8(nvOverlayLayerHint)
            overlays.initializeElement(at: at, to: overlay)
        }

        var used = 0
        for (at, node) in v.nodes.enumerated() {
            let slot = at + 1
            let own = v.nodes.indices.filter { v.nodes[$0].parent == UInt32(slot) }
            for (k, child) in own.enumerated() { kids[used + k] = UInt32(child + 1) }
            rows[slot].flags = UInt8(nvNodeRowFlagLive)
            rows[slot].primary_slot = UInt8(nvPrimarySlotNone)
            rows[slot].parent = node.parent
            rows[slot].child_off = UInt32(used)
            rows[slot].child_len = UInt32(own.count)
            used += own.count
            rects[slot] = NvTestLayoutRect(x: node.x, y: node.y, width: node.width, height: node.height)
            facts.boxKinds[slot] = node.boxKind
            facts.topLayerStates[slot] = UInt8(node.isTopLayer ? nvTopLayerStateHoisted : nvTopLayerStateNone)
            facts.layoutDirection[slot] = UInt8(v.isRtl ? nvLayoutDirRtl : nvLayoutDirLtr)
            set(0, slot, NvTables.Layout.position, node.position)
            set(0, slot, NvTables.Layout.scrollSnapAlign, node.align)
            set(0, slot, NvTables.Layout.scrollSnapStop, node.stop)
            set(1, slot, NvTables.Visual.overflowX, node.overflow)
            set(1, slot, NvTables.Visual.overflowY, node.overflow)
            if node.axes >= 0 { set(2, slot, NvTables.Scroll.axes, UInt32(node.axes)) }
        }
        let container = Int(v.container)
        set(2, container, NvTables.Scroll.scrollSnapAxis, v.axis)
        set(2, container, NvTables.Scroll.scrollSnapStrictness, v.strictness)
        set(2, container, NvTables.Scroll.scrollPaddingTop, v.padding[0])
        set(2, container, NvTables.Scroll.scrollPaddingRight, v.padding[1])
        set(2, container, NvTables.Scroll.scrollPaddingBottom, v.padding[2])
        set(2, container, NvTables.Scroll.scrollPaddingLeft, v.padding[3])
    }

    deinit {
        rows.deallocate()
        rects.deallocate()
        kids.deallocate()
        overlays.deallocate()
        views.deallocate()
        words.forEach { $0.deallocate() }
    }

    /// Writes `value` (never an optional one) and gives the node a row of the table.
    private func set(_ table: Int, _ slot: Int, _ field: FieldSpec, _ value: UInt32) {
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

    func tables(of scene: SceneReader<NvTestSceneView>) -> (layout: TableReader?, visual: TableReader?, scroll: TableReader?) {
        (scene.table(key: NvTables.Layout.key), scene.table(key: NvTables.Visual.key), scene.table(key: NvTables.Scroll.key))
    }
}
