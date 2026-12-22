import XCTest
@testable import NativeViewHost

/// `NvTransform2D.matrix` against the reference `Transform2D::to_surface_matrix_2d`
/// (`T(origin) * T(t) * S(scale) * R(deg) * T(-origin)`, clockwise degrees, Y down).
final class Transform2DTests: XCTestCase {
    private func assertMaps(_ m: NvAffine2D, _ x: Float, _ y: Float, _ ex: Float, _ ey: Float,
                            file: StaticString = #filePath, line: UInt = #line) {
        let p = m.map(x: x, y: y)
        XCTAssertEqual(p.x, ex, accuracy: 1e-4, file: file, line: line)
        XCTAssertEqual(p.y, ey, accuracy: 1e-4, file: file, line: line)
    }

    func testIdentityAndCustomOriginAlone() {
        XCTAssertTrue(NvTransform2D.identity.isIdentity)
        XCTAssertEqual(NvTransform2D.identity.matrix(width: 100, height: 50), .identity)
        XCTAssertEqual(NvTransform2D(originX: 0, originY: 1).matrix(width: 80, height: 40), .identity)
    }

    func testTranslateScaleRotateAboutOrigin() {
        assertMaps(NvTransform2D(translateX: 10, translateY: -5).matrix(width: 100, height: 50), 0, 0, 10, -5)
        let s = NvTransform2D(scaleX: 2, scaleY: 2).matrix(width: 100, height: 50)
        assertMaps(s, 50, 25, 50, 25)
        assertMaps(s, 0, 0, -50, -25)
        let r = NvTransform2D(rotateDeg: 90).matrix(width: 100, height: 50)
        assertMaps(r, 0, 0, 75, -25)
        assertMaps(r, 100, 0, 75, 75)
        // Bottom-anchored scaleY (Timeline bars): the bottom edge stays put.
        let bar = NvTransform2D(scaleY: 0.5, originY: 1).matrix(width: 20, height: 100)
        assertMaps(bar, 0, 100, 0, 100)
        assertMaps(bar, 0, 0, 0, 50)
    }

    func testScaleAppliesAfterRotationAndSurfaceOffset() {
        let m = NvTransform2D(scaleX: 2, scaleY: 1, rotateDeg: 90, originX: 0, originY: 0).matrix(width: 10, height: 10)
        assertMaps(m, 1, 0, 0, 1)
        assertMaps(m, 0, 1, -2, 0)
        // Surface coordinates: a box at (40, 40) rotated 90deg about its center (80, 60).
        let surf = NvTransform2D(rotateDeg: 90).matrix(x: 40, y: 40, width: 80, height: 40)
        assertMaps(surf, 80, 60, 80, 60)
        assertMaps(surf, 40, 40, 100, 20)
    }

    func testInvertibility() {
        XCTAssertTrue(NvAffine2D.identity.isInvertible)
        XCTAssertTrue(NvTransform2D(scaleX: 2, rotateDeg: 30).matrix(width: 10, height: 10).isInvertible)
        XCTAssertFalse(NvTransform2D(scaleX: 0).matrix(width: 10, height: 10).isInvertible)
        XCTAssertFalse(NvTransform2D(scaleX: 1e-5, scaleY: 1e-5, rotateDeg: 45).matrix(width: 10, height: 10).isInvertible)
        XCTAssertFalse(NvAffine2D(a: .infinity, b: 0, c: 0, d: 1, tx: 0, ty: 0).isInvertible)
    }

    func testSealing() {
        let t = NvTransform2D(translateX: .nan, translateY: .infinity, scaleX: .nan, scaleY: -.infinity,
                              rotateDeg: .nan, originX: 7, originY: .nan)
        XCTAssertEqual(t, NvTransform2D(originX: 1, originY: 0.5))
        XCTAssertTrue(t.isIdentity)
        let m = NvTransform2D(translateX: 5, scaleX: 2, scaleY: 2, rotateDeg: 45).matrix(width: .nan, height: -3)
        XCTAssertEqual(m.tx, 5, accuracy: 1e-4)
        XCTAssertEqual(m.ty, 0, accuracy: 1e-4)
    }

    func testSkewAndConicFillDecode() {
        let sx = NvTransform2D(originX: 0, originY: 0, skewX: 45)
        XCTAssertFalse(sx.isIdentity)
        XCTAssertTrue(sx.hasTransformOps)
        XCTAssertFalse(sx.has3D)
        assertMaps(sx.matrix(width: 100, height: 100), 10, 20, 30, 20)
        XCTAssertTrue(nvSafeSkewTan(90).isFinite)
        XCTAssertEqual(nvSafeSkewDeg(-90), -89.9, accuracy: 1e-4)

        let bytes = NvBackgroundFillView.encodeConic(
            centerX: 0.25, centerY: 0.75, startAngleRad: Float.pi / 2,
            stops: [
                NvGradientStop(offset: 0, color: Rgba(packed: 0xFF00_00FF)),
                NvGradientStop(offset: 1, color: Rgba(packed: 0xFFFF_0000)),
            ]
        )
        if case let .conic(cx, cy, startRad, stops) = NvBackgroundFillView.decode(bytes) {
            XCTAssertEqual(cx, 0.25, accuracy: 1e-5)
            XCTAssertEqual(cy, 0.75, accuracy: 1e-5)
            XCTAssertEqual(startRad, Float.pi / 2, accuracy: 1e-5)
            XCTAssertEqual(stops.count, 2)
        } else {
            XCTFail("expected conic decode")
        }
        // Reject < 2 stops and unsorted stops.
        let oneStop = NvBackgroundFillView.encodeConic(
            centerX: 0.5, centerY: 0.5, startAngleRad: 0,
            stops: [NvGradientStop(offset: 0, color: Rgba(packed: 0xFFFF_FFFF))]
        )
        XCTAssertNil(NvBackgroundFillView.decode(oneStop))
        let unsorted = NvBackgroundFillView.encodeConic(
            centerX: 0.5, centerY: 0.5, startAngleRad: 0,
            stops: [
                NvGradientStop(offset: 0.8, color: Rgba(packed: 0xFF00_00FF)),
                NvGradientStop(offset: 0.2, color: Rgba(packed: 0xFFFF_0000)),
            ]
        )
        XCTAssertNil(NvBackgroundFillView.decode(unsorted))
    }
}
