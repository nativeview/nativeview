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
            0, 0, 0x0001_0002,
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
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0, 0, 0, 0, 0, 0])))
        XCTAssertNil(NvBoxBordersView.decode(packWords([nvBoxBordersFlagRingWidth | nvBoxBordersFlagHasSemanticSlots, Float(2).bitPattern, 0, 0, 0, 0, 0, 1])))
    }
}
