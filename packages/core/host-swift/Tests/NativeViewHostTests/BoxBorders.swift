import Foundation
import NativeViewHost
import XCTest

final class BoxBordersTests: XCTestCase {
    private func packWords(_ words: [UInt32]) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity(words.count * 4)
        for w in words {
            out.append(UInt8(w & 0xFF))
            out.append(UInt8((w >> 8) & 0xFF))
            out.append(UInt8((w >> 16) & 0xFF))
            out.append(UInt8((w >> 24) & 0xFF))
        }
        return out
    }

    func testPerSideRtlLogicalAndStyles() {
        let flags: UInt32 = (0x0B << nvBoxBordersSideWidthShift)
            | (0x0D << nvBoxBordersSideColorShift)
            | (0x0E << nvBoxBordersSideStyleShift)
            | nvBoxBordersFlagLogicalInline
            | (NvBorderStyle.none_.rawValue << (nvBoxBordersStyleBitsShift + 3))
            | (NvBorderStyle.dashed.rawValue << (nvBoxBordersStyleBitsShift + 6))
            | (NvBorderStyle.dotted.rawValue << (nvBoxBordersStyleBitsShift + 9))
        let bytes = packWords([
            flags,
            Float(2.0).bitPattern, Float(3.0).bitPattern, 0, Float(6.0).bitPattern,
            0xFF00_00FF, 0, 0xFF00_FF00, 0xFFFF_0000,
        ])
        guard let dec = NvBoxBordersView.decode(bytes) else {
            return XCTFail("expected valid BoxBorders")
        }
        XCTAssertTrue(dec.logicalInline)
        XCTAssertTrue(dec.hasSides)
        XCTAssertFalse(dec.hasRing)

        let ltr = NvBoxBordersView.resolve(
            baseWidth: 1, baseColor: Rgba(packed: 0xFFFF_FFFF), baseStyle: .solid, borders: dec, isRtl: false)
        XCTAssertEqual(ltr.top, NvResolvedSideBorder(width: 2, color: Rgba(packed: 0xFF00_00FF), style: .solid))
        XCTAssertEqual(ltr.right.width, 0)
        XCTAssertEqual(ltr.right.style, .none_)
        XCTAssertEqual(ltr.bottom, NvResolvedSideBorder(width: 1, color: Rgba(packed: 0xFF00_FF00), style: .dashed))
        XCTAssertEqual(ltr.left, NvResolvedSideBorder(width: 6, color: Rgba(packed: 0xFFFF_0000), style: .dotted))

        let rtl = NvBoxBordersView.resolve(
            baseWidth: 1, baseColor: Rgba(packed: 0xFFFF_FFFF), baseStyle: .solid, borders: dec, isRtl: true)
        XCTAssertEqual(rtl.right, NvResolvedSideBorder(width: 6, color: Rgba(packed: 0xFFFF_0000), style: .dotted))
        XCTAssertEqual(rtl.left.width, 0)
        XCTAssertEqual(rtl.left.style, .none_)
    }

    func testDecoupledRingAndSemanticSlotSkip() {
        let flags: UInt32 = nvBoxBordersFlagRingWidth
            | nvBoxBordersFlagRingColor
            | nvBoxBordersFlagRingOffsetWidth
            | nvBoxBordersFlagRingOffsetColor
            | nvBoxBordersFlagRingInsetSet
            | nvBoxBordersFlagRingInset
            | nvBoxBordersFlagHasSemanticSlots
        let bytes = packWords([
            flags,
            Float(3.0).bitPattern, 0xFF3B_82F6, Float(2.0).bitPattern, 0xFFFF_FFFF,
            0x007F_007F, 0x007F_007F, 0x0001_0000,
        ])
        guard let dec = NvBoxBordersView.decode(bytes) else {
            return XCTFail("expected valid ring BoxBorders")
        }
        let res = NvBoxBordersView.resolve(
            baseWidth: 0, baseColor: Rgba(packed: 0), baseStyle: .solid, borders: dec, isRtl: false)
        guard let ring = res.ring else { return XCTFail("expected resolved ring") }
        XCTAssertEqual(ring.width, 3)
        XCTAssertEqual(ring.color.packed, 0xFF3B_82F6)
        XCTAssertEqual(ring.offsetWidth, 2)
        XCTAssertEqual(ring.offsetColor.packed, 0xFFFF_FFFF)
        XCTAssertTrue(ring.inset)
        XCTAssertEqual(ring.outsetExtent, 0)
    }

    func testRejectsMalformedPayloads() {
        XCTAssertNil(NvBoxBordersView.decode([]))
        XCTAssertNil(NvBoxBordersView.decode([1, 0, 0, 0, 0]))
        XCTAssertNil(NvBoxBordersView.decode(packWords([0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingInset, Float(2).bitPattern, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagLogicalInline, Float(2).bitPattern, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([(1 << nvBoxBordersSideStyleShift) | (5 << nvBoxBordersStyleBitsShift), 0, 0, 0, 0, 0, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth, Float.nan.bitPattern, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth, Float(-1).bitPattern, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth, 0x8000_0000, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth, Float(2).bitPattern, 0, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0, 0, 0, 0x007F_007F, 0x007F_007F, 0x007F_007F])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0, 0, 0, 0x007F_007F, 0x007F_007F, 0x007F_0000])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0xFF3B_82F6, 0, 0, 0x007F_007F, 0x007F_007F, 0x007F_0000 | nvSemanticColorCount])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0xFF3B_82F6, 0, 0, 0x007F_007F, 0x007F_007F, 0x007F_8002])))
        XCTAssertNotNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagRingColor | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0xFF3B_82F6, 0, 0, 0x007F_007F, 0x007F_007F, 0x007F_8082])))
        let dot = NvResolvedBoxBorders.dashPattern(style: .dotted, strokeWidth: 4)
        XCTAssertEqual(dot?.0 ?? -1, 0.01, accuracy: 1e-5)
        XCTAssertEqual(dot?.1 ?? -1, 8.0, accuracy: 1e-5)
        XCTAssertEqual(NvResolvedBoxBorders.doubleBorderMinWidth, 1.5, accuracy: 1e-5)
    }

    func testDashOnlyAndFullMaxWordsDecodeAndResolve() {
        let meta = nvStrokeCapRound | (nvDashAlignEven << nvBoxBordersDashAlignShift)
        let dashOnly = packWords([0, Float(10).bitPattern, Float(6).bitPattern, meta])
        guard let dec = NvBoxBordersView.decode(dashOnly) else {
            return XCTFail("expected dash-only BoxBorders to decode")
        }
        XCTAssertFalse(dec.hasSides)
        XCTAssertFalse(dec.hasRing)
        XCTAssertTrue(dec.hasDash)
        XCTAssertEqual(dec.dash, NvDashPattern(on: 10, off: 6, cap: UInt8(nvStrokeCapRound), align: UInt8(nvDashAlignEven)))

        let res = NvBoxBordersView.resolve(
            baseWidth: 2, baseColor: Rgba(packed: 0xFF00_0000), baseStyle: .dashed, borders: dec, isRtl: false)
        XCTAssertEqual(res.dash, dec.dash)
        XCTAssertEqual(res.uniformWidth(), 2)

        // uniformWidth() respects transparent solid sides, BorderStyle.none_ -> 0, and min across non-uniform sides.
        let transparent = NvBoxBordersView.resolve(
            baseWidth: 4, baseColor: Rgba(packed: 0), baseStyle: .solid, borders: nil, isRtl: false)
        XCTAssertEqual(transparent.uniformWidth(), 4)
        let noneStyle = NvBoxBordersView.resolve(
            baseWidth: 4, baseColor: Rgba(packed: 0xFFFF_FFFF), baseStyle: .none_, borders: nil, isRtl: false)
        XCTAssertEqual(noneStyle.uniformWidth(), 0)
        let nonUniform = NvResolvedBoxBorders(
            top: NvResolvedSideBorder(width: 6, color: Rgba(packed: 0xFF00_00FF), style: .solid),
            right: NvResolvedSideBorder(width: 2, color: Rgba(packed: 0), style: .solid),
            bottom: NvResolvedSideBorder(width: 4, color: Rgba(packed: 0xFF00_FF00), style: .dashed),
            left: NvResolvedSideBorder(width: 8, color: Rgba(packed: 0xFFFF_0000), style: .dotted),
            ring: nil
        )
        XCTAssertEqual(nonUniform.uniformWidth(), 2)
        let mixedNone = NvResolvedBoxBorders(
            top: NvResolvedSideBorder(width: 6, color: Rgba(packed: 0xFF00_00FF), style: .solid),
            right: NvResolvedSideBorder(width: 3, color: Rgba(packed: 0xFFFF_FFFF), style: .none_),
            bottom: NvResolvedSideBorder(width: 4, color: Rgba(packed: 0xFF00_FF00), style: .solid),
            left: NvResolvedSideBorder(width: 8, color: Rgba(packed: 0xFFFF_0000), style: .solid),
            ring: nil
        )
        XCTAssertEqual(mixedNone.uniformWidth(), 0)

        // Full 21-word payload: header (1) + sides (8) + ring (4) + semantic (3) + dash (3) + stripe (2) == nvBoxBordersMaxWords.
        let fullFlags: UInt32 = (0x01 << nvBoxBordersSideWidthShift)
            | (0x01 << nvBoxBordersSideColorShift)
            | nvBoxBordersFlagRingWidth
            | nvBoxBordersFlagHasSemanticSlots
        let stripeMeta: UInt32 = (nvEdgeStripeSideStart << nvBoxBordersStripeSideShift)
            | (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift)
            | (300 << nvBoxBordersStripeWidthShift)
        let full = packWords([
            fullFlags,
            Float(3).bitPattern, 0, 0, 0,
            0xFF11_2233, 0, 0, 0,
            Float(2).bitPattern, 0, 0, 0,
            0x007F_0000, 0x007F_007F, 0x007F_007F,
            Float(8).bitPattern, Float(4).bitPattern, nvStrokeCapSquare,
            0xFFEB_6325, stripeMeta,
        ])
        XCTAssertEqual(full.count, Int(nvBoxBordersMaxWords) * 4)
        guard let fullDec = NvBoxBordersView.decode(full) else {
            return XCTFail("expected full 21-word BoxBorders to decode")
        }
        XCTAssertEqual(fullDec.dash, NvDashPattern(on: 8, off: 4, cap: UInt8(nvStrokeCapSquare), align: UInt8(nvDashAlignRaw)))
        XCTAssertEqual(fullDec.stripe, NvEdgeStripe(side: UInt8(nvEdgeStripeSideStart), width: 3.0, color: Rgba(packed: 0xFFEB_6325)))

        let ltrRes = NvBoxBordersView.resolve(
            baseWidth: 0, baseColor: Rgba(packed: 0), baseStyle: .solid, borders: fullDec, isRtl: false)
        XCTAssertTrue(ltrRes.isFlatClippedSide(0))
        XCTAssertTrue(ltrRes.hasAnyFlatClippedSide)
        XCTAssertEqual(ltrRes.stripe, NvResolvedEdgeStripe(side: 3, width: 3.0, color: Rgba(packed: 0xFFEB_6325)))
        let rtlFollow = NvBoxBordersView.resolve(
            baseWidth: 0, baseColor: Rgba(packed: 0), baseStyle: .solid, borders: fullDec, isRtl: true, followCurve: true)
        XCTAssertFalse(rtlFollow.isFlatClippedSide(0))
        XCTAssertEqual(rtlFollow.stripe?.side, 1)

        // Reject malformed trailing dash and stripe sections.
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, Float(0).bitPattern, Float(0).bitPattern, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, 0x8000_0000, Float(4).bitPattern, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, Float(4).bitPattern, Float(-1).bitPattern, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, Float(4).bitPattern, Float(4).bitPattern, 3]))) // cap > 2
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, Float(4).bitPattern, Float(4).bitPattern, 1 << 3]))) // reserved bit
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, 0xFF00_0000, stripeMeta | (1 << 27)]))) // stripe reserved bit
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, 0xFF00_0000, (6 << nvBoxBordersStripeSideShift) | (nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift) | (400 << nvBoxBordersStripeWidthShift)])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([0, 0xFF00_0000, nvBoxBordersStripeSemNone << nvBoxBordersStripeSemShift]))) // width == 0
    }

    func testResolveDashPatternAndRRectPerimeter() {
        // Round cap compensation preserves period: path_on + path_off == v_on + v_off.
        let p = NvDashPattern(on: 10, off: 6, cap: UInt8(nvStrokeCapRound), align: UInt8(nvDashAlignRaw))
        guard let r = NvResolvedBoxBorders.resolveDashPattern(style: .dashed, strokeWidth: 4, perimeterPx: 0, pattern: p) else {
            return XCTFail("expected resolved dash")
        }
        XCTAssertEqual(r.on, 6, accuracy: 1e-5)
        XCTAssertEqual(r.off, 10, accuracy: 1e-5)
        XCTAssertEqual(r.on + r.off, 16, accuracy: 1e-5)
        XCTAssertEqual(r.cap, UInt8(nvStrokeCapRound))

        // Even alignment distributes integer periods around closed perimeter while preserving cap compensation.
        let pe = NvDashPattern(on: 10, off: 6, cap: UInt8(nvStrokeCapRound), align: UInt8(nvDashAlignEven))
        guard let re = NvResolvedBoxBorders.resolveDashPattern(style: .dashed, strokeWidth: 4, perimeterPx: 100, pattern: pe) else {
            return XCTFail("expected evenly aligned resolved dash")
        }
        let period = re.on + re.off
        XCTAssertEqual(100 / period, (100 / period).rounded(), accuracy: 1e-4)

        // Out-of-range cap/align values clamp defensively to butt/raw.
        let badMeta = NvDashPattern(on: 10, off: 6, cap: 99, align: 99)
        guard let rc = NvResolvedBoxBorders.resolveDashPattern(style: .dashed, strokeWidth: 4, perimeterPx: 100, pattern: badMeta) else {
            return XCTFail("expected clamped resolved dash")
        }
        XCTAssertEqual(rc.cap, UInt8(nvStrokeCapButt))
        XCTAssertEqual(rc.on, 10, accuracy: 1e-5)
        XCTAssertEqual(rc.off, 6, accuracy: 1e-5)

        // Solid/double/none styles return nil even with a dash pattern.
        XCTAssertNil(NvResolvedBoxBorders.resolveDashPattern(style: .solid, strokeWidth: 2, perimeterPx: 100, pattern: pe))

        // Rounded-rect perimeter: G2 clothoid pulls inward slightly vs circular arc, stays < sharp rect.
        let rectP = NvResolvedBoxBorders.rrectPerimeter(width: 100, height: 60, radius: 0, continuous: false)
        let circP = NvResolvedBoxBorders.rrectPerimeter(width: 100, height: 60, radius: 16, continuous: false)
        let squircleP = NvResolvedBoxBorders.rrectPerimeter(width: 100, height: 60, radius: 16, continuous: true)
        XCTAssertEqual(rectP, 320, accuracy: 1e-3)
        XCTAssertLessThan(circP, rectP)
        XCTAssertGreaterThan(squircleP, circP - 5.0)
        XCTAssertLessThan(squircleP, rectP)
    }
}
