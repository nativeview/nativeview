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

/// The scene of one vector.
private final class SnapScene {
    private let scene: VectorScene

    init(_ v: ScrollSnapVector) {
        scene = VectorScene(
            parents: v.nodes.map(\.parent),
            hoisted: v.nodes.indices.filter { v.nodes[$0].isTopLayer }.map { $0 + 1 },
            tables: [
                (NvTables.Layout.key, Int(NvTables.Layout.words), NvTables.Layout.defaults),
                (NvTables.Visual.key, Int(NvTables.Visual.words), NvTables.Visual.defaults),
                (NvTables.Scroll.key, Int(NvTables.Scroll.words), NvTables.Scroll.defaults),
            ]
        )
        for (at, node) in v.nodes.enumerated() {
            let slot = at + 1
            scene.setRect(slot, node.x, node.y, node.width, node.height)
            scene.facts.boxKinds[slot] = node.boxKind
            scene.facts.layoutDirection[slot] = UInt8(v.isRtl ? nvLayoutDirRtl : nvLayoutDirLtr)
            scene.set(0, slot, NvTables.Layout.position, node.position)
            scene.set(0, slot, NvTables.Layout.scrollSnapAlign, node.align)
            scene.set(0, slot, NvTables.Layout.scrollSnapStop, node.stop)
            scene.set(1, slot, NvTables.Visual.overflowX, node.overflow)
            scene.set(1, slot, NvTables.Visual.overflowY, node.overflow)
            if node.axes >= 0 { scene.set(2, slot, NvTables.Scroll.axes, UInt32(node.axes)) }
        }
        let container = Int(v.container)
        scene.set(2, container, NvTables.Scroll.scrollSnapAxis, v.axis)
        scene.set(2, container, NvTables.Scroll.scrollSnapStrictness, v.strictness)
        scene.set(2, container, NvTables.Scroll.scrollPaddingTop, v.padding[0])
        scene.set(2, container, NvTables.Scroll.scrollPaddingRight, v.padding[1])
        scene.set(2, container, NvTables.Scroll.scrollPaddingBottom, v.padding[2])
        scene.set(2, container, NvTables.Scroll.scrollPaddingLeft, v.padding[3])
    }

    func open() throws -> SceneReader<NvTestSceneView> { try scene.open() }

    func tables(of scene: SceneReader<NvTestSceneView>) -> (layout: TableReader?, visual: TableReader?, scroll: TableReader?) {
        (scene.table(key: NvTables.Layout.key), scene.table(key: NvTables.Visual.key), scene.table(key: NvTables.Scroll.key))
    }
}
