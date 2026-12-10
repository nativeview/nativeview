import CNvAbi
import CNvHostTestABI
import CoreGraphics
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

/// Encodes the 180° check-badge cutout card (`BoxShape::rect(r).cutout(TopLeft, Cutout::circle(24).gap(4).hug_deg(180))`)
/// matching `packages/core/tables/tests/suite/box_shape.rs`.
private func encodeCheckBadge180Cutout(radius r: Float = 16.0) -> [UInt8] {
    let c = r * Float(2.0).squareRoot()
    let verts: [(Float, Float, Float, Float)] = [
        (0, 0, 0, c),
        (0, c, 0, 2 * c),
        (0, 2 * c, 0, c),
        (0, c, 0, 0),
        (1, 0, 0, 0),
        (1, 0, 1, 0),
        (0, 0, 1, 0),
    ]
    var out: [UInt8] = []
    out.reserveCapacity((2 + verts.count * 6) * 4)
    func putU32(_ v: UInt32) {
        out.append(UInt8(v & 0xFF))
        out.append(UInt8((v >> 8) & 0xFF))
        out.append(UInt8((v >> 16) & 0xFF))
        out.append(UInt8((v >> 24) & 0xFF))
    }
    func putF32(_ f: Float) { putU32(f.bitPattern) }
    putU32(2) // TAG_ROUNDED_POLYGON
    putU32(UInt32(verts.count))
    for (xp, xpx, yp, ypx) in verts {
        putF32(xp); putF32(xpx)
        putF32(yp); putF32(ypx)
        putF32(r); putF32(0)
    }
    return out
}

private func evalCubic(
    _ p0: (Float, Float), _ c1: (Float, Float), _ c2: (Float, Float), _ p3: (Float, Float), t: Float
) -> (Float, Float) {
    let mt = 1 - t
    let mt2 = mt * mt
    let t2 = t * t
    return (
        mt2 * mt * p0.0 + 3 * mt2 * t * c1.0 + 3 * mt * t2 * c2.0 + t2 * t * p3.0,
        mt2 * mt * p0.1 + 3 * mt2 * t * c1.1 + 3 * mt * t2 * c2.1 + t2 * t * p3.1
    )
}

final class BoxShapeTests: XCTestCase {
    override func tearDown() {
        NvBoxShape.resetBindings()
        super.tearDown()
    }

    private func bindLiveRuntimeOrSkip() throws {
        if NvBoxShape.isAvailable { return }
        guard let path = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !path.isEmpty else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            let reason = dlerror().map { String(cString: $0) } ?? "unknown"
            XCTFail("dlopen(\(path)) failed: \(reason)")
            return
        }
        XCTAssertTrue(NvBoxShape.bind(libraryHandle: lib), "libnv_runtime exports nv_box_shape_* symbols")
    }

    func testResourceKindsAndActivityChecksMatchSchema() {
        XCTAssertEqual(NvBoxShape.resourceKind, Key64.of("nv.res.box_shape"))
        XCTAssertEqual(NvBoxShape.resourceKind, NvTables.Visual.borderShapeResourceKind)
        XCTAssertEqual(NvBoxShadowsView.resourceKind, Key64.of("nv.res.box_shadows"))
        XCTAssertEqual(NvBoxShadowsView.resourceKind, NvTables.Visual.boxShadowsResourceKind)

        XCTAssertFalse(NvBoxShape.isActive([]))
        XCTAssertFalse(NvBoxShape.isActive([0, 0, 0]))
        XCTAssertFalse(NvBoxShape.isActive([0, 0, 0, 0])) // TAG_NONE
        XCTAssertTrue(NvBoxShape.isActive(encodeCheckBadge180Cutout()))
    }

    func testBoxShadowsRoundTripAndValidation() {
        let shadows = [
            NvBoxShadow(offsetX: 0, offsetY: 6, blurRadius: 16, spreadRadius: 2, color: Rgba(r: 0, g: 0, b: 0, a: 80), inset: false),
            NvBoxShadow(offsetX: -2, offsetY: 1, blurRadius: 4, spreadRadius: -1, color: Rgba(r: 255, g: 255, b: 255, a: 120), inset: true),
        ]
        let encoded = NvBoxShadowsView.encode(shadows)
        XCTAssertEqual(NvBoxShadowsView.decode(encoded), shadows)

        // Reject negative blur, invalid inset (> 1), and truncated payloads.
        var badBlur = NvBoxShadowsView.encode([NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: -1, spreadRadius: 0, color: Rgba(packed: 0xFF00_0000))])
        XCTAssertNil(NvBoxShadowsView.decode(badBlur))
        badBlur.removeLast()
        XCTAssertNil(NvBoxShadowsView.decode(badBlur))

        var badInset = NvBoxShadowsView.encode([NvBoxShadow(offsetX: 0, offsetY: 0, blurRadius: 2, spreadRadius: 0, color: Rgba(packed: 0xFF00_0000), inset: true)])
        badInset[badInset.count - 4] = 2
        XCTAssertNil(NvBoxShadowsView.decode(badInset))
    }

    func testResolveHeapFallbackAndScratchReuseOnTruncation() {
        // Stub emitting 150 verbs (> 128 stack cap) to exercise status == 2 retry and scratch reuse.
        let stubResolve: NvBoxShapeResolveFn = { _, _, x, y, w, h, _, outV, vCap, outC, cCap, outVN, outCN in
            let totalV: UInt32 = 150
            let totalC: UInt32 = 2 + 148 * 2
            outVN?.pointee = totalV
            outCN?.pointee = totalC
            if vCap < totalV || cCap < totalC { return 2 }
            guard let outV, let outC else { return 0 }
            outV[0] = NvPathVerb.moveTo.rawValue
            outC[0] = x; outC[1] = y
            for i in 1..<149 {
                outV[i] = NvPathVerb.lineTo.rawValue
                outC[i * 2] = x + w * Float(i) / 149.0
                outC[i * 2 + 1] = y + h
            }
            outV[149] = NvPathVerb.close.rawValue
            return 1
        }
        let stubContains: NvBoxShapeContainsPointFn = { _, _, px, py, w, h in
            (px >= 0 && px <= w && py >= 0 && py <= h) ? 1 : 0
        }
        NvBoxShape.bind(resolve: stubResolve, containsPoint: stubContains)
        XCTAssertTrue(NvBoxShape.isAvailable)

        var scratch = NvBoxShapeScratch()
        var cmds: [NvPathCommand] = []
        let ok = NvBoxShape.resolve(
            bytes: [1, 0, 0, 0], in: CGRect(x: 10, y: 20, width: 100, height: 50), scratch: &scratch
        ) { cmds.append($0) }
        XCTAssertTrue(ok)
        XCTAssertEqual(cmds.count, 150)
        XCTAssertEqual(cmds.first, .moveTo(x: 10, y: 20))
        XCTAssertEqual(cmds.last, .close)
        XCTAssertTrue(NvBoxShape.containsPoint(bytes: [1, 0, 0, 0], x: 50, y: 25, width: 100, height: 50))
        XCTAssertFalse(NvBoxShape.containsPoint(bytes: [1, 0, 0, 0], x: -1, y: 25, width: 100, height: 50))
    }

    func testLiveRuntimeCheckBadge180CutoutGeometryAndHitTesting() throws {
        try bindLiveRuntimeOrSkip()
        let r: Float = 16.0
        let c = r * Float(2.0).squareRoot()
        let bytes = encodeCheckBadge180Cutout(radius: r)

        for (w, h) in [(Float(240), Float(120)), (Float(420), Float(200))] {
            // Concave 180° cutout must miss.
            XCTAssertFalse(NvBoxShape.containsPoint(bytes: bytes, x: c, y: c, width: w, height: h))
            XCTAssertFalse(NvBoxShape.containsPoint(bytes: bytes, x: 2, y: 2, width: w, height: h))
            XCTAssertFalse(NvBoxShape.containsPoint(bytes: bytes, x: c + r * 0.65, y: c + r * 0.65, width: w, height: h))
            // Rounded bottom-right corner outside arc must miss.
            XCTAssertFalse(NvBoxShape.containsPoint(bytes: bytes, x: w - 1, y: h - 1, width: w, height: h))

            // Points outside the 180° hug arc inside the card must hit.
            let diag = (r + 1.5) / Float(2.0).squareRoot()
            XCTAssertTrue(NvBoxShape.containsPoint(bytes: bytes, x: c + diag, y: c + diag, width: w, height: h))
            XCTAssertTrue(NvBoxShape.containsPoint(bytes: bytes, x: c + r + 1.5, y: c, width: w, height: h))
            XCTAssertTrue(NvBoxShape.containsPoint(bytes: bytes, x: c, y: c + r + 1.5, width: w, height: h))
            XCTAssertTrue(NvBoxShape.containsPoint(bytes: bytes, x: w - 30, y: h - 30, width: w, height: h))

            // Verify emitted cubics on the 180° hug arc lie on circle `(c, c), r`.
            var cur: (Float, Float) = (0, 0)
            var arcSamples = 0
            var sawClose = false
            let resolved = NvBoxShape.resolve(bytes: bytes, x: 0, y: 0, width: w, height: h, inset: 0) { cmd in
                switch cmd {
                case let .moveTo(x, y), let .lineTo(x, y):
                    cur = (x, y)
                case let .cubicTo(c1x, c1y, c2x, c2y, x, y):
                    let d0 = hypot(cur.0 - c, cur.1 - c)
                    let d3 = hypot(x - c, y - c)
                    if abs(d0 - r) < 0.05 && abs(d3 - r) < 0.05 {
                        for step in 1..<8 {
                            let pt = evalCubic(cur, (c1x, c1y), (c2x, c2y), (x, y), t: Float(step) / 8.0)
                            XCTAssertLessThan(abs(hypot(pt.0 - c, pt.1 - c) - r), 0.05)
                            arcSamples += 1
                        }
                    }
                    cur = (x, y)
                case .close:
                    sawClose = true
                }
            }
            XCTAssertTrue(resolved)
            XCTAssertTrue(sawClose)
            XCTAssertGreaterThanOrEqual(arcSamples, 14)

            // Verify positive inset (inner clip) and negative inset (focus outline) both resolve cleanly.
            var innerCount = 0
            XCTAssertTrue(NvBoxShape.resolve(bytes: bytes, x: 0, y: 0, width: w, height: h, inset: 2) { _ in innerCount += 1 })
            XCTAssertGreaterThan(innerCount, 4)
            var outerCount = 0
            XCTAssertTrue(NvBoxShape.resolve(bytes: bytes, x: 0, y: 0, width: w, height: h, inset: -4) { _ in outerCount += 1 })
            XCTAssertGreaterThan(outerCount, 4)
        }
    }

    func testLiveRuntimeBoxShapeHotPathZeroAllocations() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        try bindLiveRuntimeOrSkip()
        guard nv_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc hook on this platform") }
        _ = nv_test_alloc_count_end()

        let bytes = encodeCheckBadge180Cutout(radius: 16.0)
        // Warm up symbol table lookup once before counting.
        _ = NvBoxShape.containsPoint(bytes: bytes, x: 100, y: 60, width: 240, height: 120)
        _ = NvBoxShape.resolve(bytes: bytes, x: 0, y: 0, width: 240, height: 120, inset: 0) { _ in }

        XCTAssertEqual(nv_test_alloc_count_begin(), 1)
        var verbs = 0
        for _ in 0..<64 {
            _ = NvBoxShape.resolve(bytes: bytes, x: 0, y: 0, width: 240, height: 120, inset: 0) { _ in verbs &+= 1 }
            if NvBoxShape.containsPoint(bytes: bytes, x: 120, y: 60, width: 240, height: 120) { verbs &+= 1 }
        }
        let allocs = nv_test_alloc_count_end()
        XCTAssertGreaterThan(verbs, 0)
        XCTAssertEqual(allocs, 0, "NvBoxShape.resolve and containsPoint must allocate 0 bytes on stack fast path")
        #endif
    }
}
