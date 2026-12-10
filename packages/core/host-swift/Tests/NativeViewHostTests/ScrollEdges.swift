import XCTest
@testable import NativeViewHost

final class ScrollEdgesTests: XCTestCase {
    func testFadingEdgeStops() {
        // At top: only bottom fades.
        let top = NvFadingEdgeStops.computeExtents(scrollOffset: 0, contentExtent: 500, viewportExtent: 200, fadingEdgeLength: 40)
        XCTAssertEqual(top.0, 0, accuracy: 0.001)
        XCTAssertEqual(top.1, 40, accuracy: 0.001)
        let sTop = NvFadingEdgeStops.maskStops(startPx: top.0, endPx: top.1, viewportExtent: 200)
        XCTAssertEqual(sTop?.a0, 1)
        XCTAssertEqual(sTop?.a3, 0)

        // Mid-scroll: both edges fade.
        let mid = NvFadingEdgeStops.computeExtents(scrollOffset: 100, contentExtent: 500, viewportExtent: 200, fadingEdgeLength: 40)
        XCTAssertEqual(mid.0, 40, accuracy: 0.001)
        XCTAssertEqual(mid.1, 40, accuracy: 0.001)
        let sMid = NvFadingEdgeStops.maskStops(startPx: mid.0, endPx: mid.1, viewportExtent: 200)
        XCTAssertEqual(sMid?.a0, 0)
        XCTAssertEqual(sMid?.a3, 0)

        // Non-overflowing content: no fade.
        let flat = NvFadingEdgeStops.computeExtents(scrollOffset: 0, contentExtent: 150, viewportExtent: 200, fadingEdgeLength: 40)
        XCTAssertNil(NvFadingEdgeStops.maskStops(startPx: flat.0, endPx: flat.1, viewportExtent: 200))

        // Two-axis `NvScrollFadingStops.resolve`.
        let both = NvScrollFadingStops.resolve(
            scrollX: 100, scrollY: 0, contentW: 500, contentH: 500,
            viewportW: 200, viewportH: 200, fadingEdgeLength: 40, allowX: true, allowY: true
        )
        XCTAssertTrue(both.isActive)
        XCTAssertEqual(both.x?.a0, 0); XCTAssertEqual(both.x?.a3, 0)
        XCTAssertEqual(both.y?.a0, 1); XCTAssertEqual(both.y?.a3, 0)
    }

    func testPagingSnapTargetMath() {
        XCTAssertEqual(NvPagingSnapTarget.snapAxis(offset: 140, viewport: 200, content: 600), 200, accuracy: 0.001)
        XCTAssertEqual(NvPagingSnapTarget.snapAxis(offset: 90, viewport: 200, content: 600), 0, accuracy: 0.001)
        XCTAssertEqual(NvPagingSnapTarget.snapAxis(offset: 360, viewport: 200, content: 500), 300, accuracy: 0.001)
        XCTAssertEqual(NvPagingSnapTarget.snapAxis(offset: 50, viewport: 200, content: 200), 0, accuracy: 0.001)
        XCTAssertEqual(NvPagingSnapTarget.snapAxis(offset: .nan, viewport: 200, content: 600), 0, accuracy: 0.001)

        let v = NvPagingSnapTarget.resolve(axes: .vertical, x: 45, y: 140, viewportW: 100, viewportH: 200, contentW: 400, contentH: 600)
        XCTAssertEqual(v, NvPagingSnapTarget(x: 45, y: 200))
        let h = NvPagingSnapTarget.resolve(axes: .horizontal, x: 160, y: 45, viewportW: 200, viewportH: 100, contentW: 600, contentH: 400)
        XCTAssertEqual(h, NvPagingSnapTarget(x: 200, y: 45))
        let b = NvPagingSnapTarget.resolve(axes: .both, x: 160, y: 290, viewportW: 200, viewportH: 200, contentW: 600, contentH: 600)
        XCTAssertEqual(b, NvPagingSnapTarget(x: 200, y: 200))
    }
}
