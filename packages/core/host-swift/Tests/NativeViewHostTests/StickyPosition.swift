import XCTest
@testable import NativeViewHost

final class StickyPositionTests: XCTestCase {
    /// Any box can stick, also one whose own children are in normal flow (`display: block`).
    func testEveryBoxCanStick() throws {
        let kinds: [(UInt32, Bool)] = [
            (nvBoxKindBox, true), (nvBoxKindFlow, true), (nvBoxKindContents, false), (nvBoxKindNone, false),
        ]
        let scene = VectorScene(
            parents: [0] + kinds.map { _ in 1 },
            tables: [(NvTables.Layout.key, Int(NvTables.Layout.words), NvTables.Layout.defaults)]
        )
        for (at, kind) in kinds.enumerated() {
            scene.facts.boxKinds[at + 2] = UInt8(kind.0)
            scene.set(0, at + 2, NvTables.Layout.position, UInt32(NvPosition.sticky.rawValue))
        }
        let reader = try scene.open()
        let layout = reader.table(key: NvTables.Layout.key)
        for (at, kind) in kinds.enumerated() {
            XCTAssertEqual(nvIsStickyNode(reader, layout: layout, at: at + 2), kind.1, "box kind \(kind.0)")
        }
    }

    func testClampStickyAxisMatchesCanonicalVectors() {
        XCTAssertEqual(nvClampStickyAxis(itemPos: 120, itemSize: 40, cbPos: 100, cbSize: 400, vpPos: 0, vpSize: 300, scroll: 0, minInset: 10, maxInset: nil, startWins: true), 0, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 120, itemSize: 40, cbPos: 100, cbSize: 400, vpPos: 0, vpSize: 300, scroll: 200, minInset: 10, maxInset: nil, startWins: true), 90, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 120, itemSize: 40, cbPos: 100, cbSize: 400, vpPos: 0, vpSize: 300, scroll: 480, minInset: 10, maxInset: nil, startWins: true), 340, accuracy: 1e-4)

        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 40, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 0, minInset: 10, maxInset: 10, startWins: true), -350, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 40, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 400, minInset: 10, maxInset: 10, startWins: true), 0, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 40, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 600, minInset: 10, maxInset: 10, startWins: true), 110, accuracy: 1e-4)

        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 300, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 0, minInset: 10, maxInset: 10, startWins: true), -490, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 300, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 600, minInset: 10, maxInset: 10, startWins: true), 110, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 300, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 0, minInset: 10, maxInset: 10, startWins: false), -500, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 500, itemSize: 300, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 400, minInset: nil, maxInset: 10, startWins: true), -100, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 0, itemSize: 300, cbPos: 0, cbSize: 1000, vpPos: 0, vpSize: 200, scroll: 200, minInset: 10, maxInset: nil, startWins: false), 100, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 100, itemSize: 100, cbPos: -400, cbSize: 600, vpPos: 0, vpSize: 200, scroll: -200, minInset: nil, maxInset: 10, startWins: false), -210, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: 100, itemSize: 40, cbPos: 0, cbSize: 500, vpPos: 0, vpSize: 300, scroll: 120, minInset: -10, maxInset: nil, startWins: true), 10, accuracy: 1e-4)
        XCTAssertEqual(nvClampStickyAxis(itemPos: .nan, itemSize: 40, cbPos: 0, cbSize: 400, vpPos: 0, vpSize: 200, scroll: .infinity, minInset: nil, maxInset: nil, startWins: true), 0)

        XCTAssertLessThan(nvStickyPaintRank(zIndex: -1, isSticky: true), nvStickyPaintRank(zIndex: 0, isSticky: false))
        XCTAssertLessThan(nvStickyPaintRank(zIndex: 0, isSticky: false), nvStickyPaintRank(zIndex: 0, isSticky: true))
        XCTAssertLessThan(nvStickyPaintRank(zIndex: 0, isSticky: true), nvStickyPaintRank(zIndex: 1, isSticky: false))
    }
}
