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

        // RTL horizontal fading stops (`scrollX ∈ [-maxScroll, 0]`).
        let rtlStart = NvScrollFadingStops.resolve(
            scrollX: 0, scrollY: 0, contentW: 500, contentH: 200,
            viewportW: 200, viewportH: 200, fadingEdgeLength: 40, allowX: true, allowY: false, isRtl: true
        )
        XCTAssertEqual(rtlStart.x?.a0, 0); XCTAssertEqual(rtlStart.x?.a3, 1)
        let rtlMid = NvScrollFadingStops.resolve(
            scrollX: -150, scrollY: 0, contentW: 500, contentH: 200,
            viewportW: 200, viewportH: 200, fadingEdgeLength: 40, allowX: true, allowY: false, isRtl: true
        )
        XCTAssertEqual(rtlMid.x?.a0, 0); XCTAssertEqual(rtlMid.x?.a3, 0)
        let rtlEnd = NvScrollFadingStops.resolve(
            scrollX: -300, scrollY: 0, contentW: 500, contentH: 200,
            viewportW: 200, viewportH: 200, fadingEdgeLength: 40, allowX: true, allowY: false, isRtl: true
        )
        XCTAssertEqual(rtlEnd.x?.a0, 1); XCTAssertEqual(rtlEnd.x?.a3, 0)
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

    func testItemSnapAxisSolverAndEventIndex() throws {
        let cards: [NvItemSnapSpan] = [
            NvItemSnapSpan(start: 0, extent: 200, align: .center, stop: .normal, index: 0),
            NvItemSnapSpan(start: 220, extent: 200, align: .center, stop: .always, index: 1),
            NvItemSnapSpan(start: 440, extent: 200, align: .center, stop: .normal, index: 2),
            NvItemSnapSpan(start: 660, extent: 200, align: .center, stop: .normal, index: 3),
        ]
        // Fast fling from 0 past card 1 (Always) must stop at card 1 (center = 320 - 150 = 170).
        let alwaysParams = NvItemSnapAxisParams(
            currentOffset: 0, projectedOffset: 560, velocity: 1200, viewport: 300,
            minOffset: 0, maxOffset: 560, strictness: .mandatory
        )
        let alwaysRes = nvResolveItemSnapAxis(params: alwaysParams) { emit in cards.forEach(emit) }
        XCTAssertEqual(alwaysRes?.itemIndex, 1)
        XCTAssertEqual(alwaysRes?.offset ?? -1, 170, accuracy: 0.01)

        // Proximity miss (dist = 110 > 300 * 0.30 = 90) -> nil.
        let proxParams = NvItemSnapAxisParams(
            currentOffset: 280, projectedOffset: 280, velocity: 0, viewport: 300,
            minOffset: 0, maxOffset: 560, strictness: .proximity
        )
        XCTAssertNil(nvResolveItemSnapAxis(params: proxParams) { emit in cards.forEach(emit) })

        // RTL Start aligns item right edge with snapport end (viewport - padEnd).
        let rtlOff = nvItemSnapOffset(
            itemStart: 200, itemExtent: 100, align: .start, viewport: 300,
            minOffset: 0, maxOffset: 500, padStart: 0, padEnd: 20, isRtl: true
        )
        XCTAssertEqual(rtlOff ?? -1, 20, accuracy: 0.01)

        // EventCodec pushScrollSnap encodes itemIndexPlusOne in payload word 4.
        var batch = EventBatchBuilder()
        batch.pushScrollSnap(surface: 1, node: 7, timestamp: 99, x: 170, y: 0, contentWidth: 860, contentHeight: 200, itemIndexPlusOne: 2)
        let wire = batch.toWireBytes()
        try EventBatchReader.withValidatedWire(wire) { r in
            let rec = try XCTUnwrap(r.record(at: 0))
            XCTAssertEqual(rec.p4, 2)
        }
    }
}
