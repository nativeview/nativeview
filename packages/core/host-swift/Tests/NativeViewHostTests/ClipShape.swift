import XCTest
@testable import NativeViewHost

final class ClipShapeTests: XCTestCase {
    func testRoundTripsAndRejectsHostilePayloads() {
        let cases: [NvClipShape] = [
            .none,
            .inset(top: 0.1, right: 0.2, bottom: 0.15, left: 0.05, radius: 12),
            .circle(cx: 0.5, cy: 0.5, radius: 0.4),
            .ellipse(cx: 0.5, cy: 0.5, rx: 0.45, ry: 0.25),
            .polygon([NvClipPoint(x: 0.5, y: 0), NvClipPoint(x: 1, y: 1), NvClipPoint(x: 0, y: 1)]),
        ]
        for shape in cases {
            let bytes = shape.encode()
            XCTAssertEqual(NvClipShape.decode(bytes), shape)
        }
        XCTAssertFalse(NvClipShape.none.isActive)
        XCTAssertTrue(NvClipShape.circle(cx: 0.5, cy: 0.5, radius: 0.5).isActive)
        // Hostile / malformed inputs return nil.
        XCTAssertNil(NvClipShape.decode([]))
        XCTAssertNil(NvClipShape.decode([1, 0, 0]))
        XCTAssertNil(NvClipShape.decode([99, 0, 0, 0]))
        // Negative radius rejected.
        XCTAssertNil(NvClipShape.decode(NvClipShape.circle(cx: 0.5, cy: 0.5, radius: -1).encode()))
        // NaN rejected.
        XCTAssertNil(NvClipShape.decode(NvClipShape.circle(cx: .nan, cy: 0.5, radius: 0.5).encode()))
        // Trailing bytes rejected.
        var trailing = NvClipShape.none.encode()
        trailing.append(contentsOf: [0, 0, 0, 0])
        XCTAssertNil(NvClipShape.decode(trailing))
    }

    func testCircleRadiusAndFadingEdgeStops() {
        let r = NvClipShape.resolveCircleRadiusPx(0.5, width: 100, height: 100)
        XCTAssertEqual(r, 50, accuracy: 0.01)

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

        // Shared `resolveInsetRect`, `containsPoint` (EvenOdd star + inset), and `NvScrollFadingStops.resolve`.
        let inset = NvClipShape.inset(top: 10, right: 20, bottom: 10, left: 20, radius: 12)
        XCTAssertEqual(inset.resolveInsetRect(width: 100, height: 100), NvClipShape.InsetRect(x: 20, y: 10, width: 60, height: 80, radius: 12))
        XCTAssertNil(inset.resolveInsetRect(width: 30, height: 100))
        XCTAssertTrue(inset.containsPoint(x: 50, y: 50, width: 100, height: 100))
        XCTAssertFalse(inset.containsPoint(x: 21, y: 11, width: 100, height: 100))

        let star = NvClipShape.polygon([
            NvClipPoint(x: 0.5, y: 0), NvClipPoint(x: 0.8, y: 1), NvClipPoint(x: 0, y: 0.38),
            NvClipPoint(x: 1, y: 0.38), NvClipPoint(x: 0.2, y: 1),
        ])
        XCTAssertFalse(star.containsPoint(x: 50, y: 52, width: 100, height: 100))
        XCTAssertTrue(star.containsPoint(x: 50, y: 20, width: 100, height: 100))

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
