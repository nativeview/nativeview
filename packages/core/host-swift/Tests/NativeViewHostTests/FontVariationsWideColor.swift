import XCTest
@testable import NativeViewHost

final class FontVariationsWideColorTests: XCTestCase {
    private static func putU32(_ v: UInt32, into out: inout [UInt8]) {
        out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
        out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
    }

    func testFontVariationsRoundTripCanonicalizationAndRejection() {
        let wght = NvFontVariationAxis(tag: "wght", value: 650)!
        let opsz = NvFontVariationAxis(tag: "opsz", value: 24)!
        let slnt = NvFontVariationAxis(tag: "slnt", value: -0.0)!
        XCTAssertEqual(wght.tagBeU32, 0x7767_6874)
        XCTAssertEqual(wght.tagString, "wght")
        XCTAssertEqual(slnt.value.bitPattern, 0)
        XCTAssertNil(NvFontVariationAxis(tag: "wgt", value: 400))
        XCTAssertNil(NvFontVariationAxis(tagBeU32: 0x1F61_6263, value: 1))

        let encoded = NvFontVariationsView.encode([
            NvFontVariationAxis(tag: "wght", value: 400)!,
            opsz,
            wght,
            slnt,
        ])
        guard let decoded = NvFontVariationsView.decode(encoded) else {
            return XCTFail("expected valid font_variations decode")
        }
        XCTAssertEqual(decoded.count, 3)
        XCTAssertEqual(decoded.axes, [opsz, slnt, wght])
        XCTAssertEqual(decoded.toCssString(), "\"opsz\" 24, \"slnt\" 0, \"wght\" 650")

        // Empty list -> "normal".
        let emptyEnc = NvFontVariationsView.encode([])
        XCTAssertEqual(emptyEnc.count, 4)
        let emptyDec = NvFontVariationsView.decode(emptyEnc)
        XCTAssertEqual(emptyDec?.isEmpty, true)
        XCTAssertEqual(emptyDec?.toCssString(), "normal")

        // CSS escaping for `"` and `\`.
        let tricky = NvFontVariationAxis(tag: "a\"\\z", value: 1)!
        let trickyView = NvFontVariationsView.decode(NvFontVariationsView.encode([tricky]))
        XCTAssertEqual(trickyView?.toCssString(), "\"a\\\"\\\\z\" 1")

        // Reject malformed wire payloads.
        XCTAssertNil(NvFontVariationsView.decode([]))
        XCTAssertNil(NvFontVariationsView.decode([1, 0, 0]))
        var negZero: [UInt8] = []
        Self.putU32(1, into: &negZero); Self.putU32(slnt.tagBeU32, into: &negZero); Self.putU32(0x8000_0000, into: &negZero)
        XCTAssertNil(NvFontVariationsView.decode(negZero))

        var dup: [UInt8] = []
        Self.putU32(2, into: &dup)
        Self.putU32(wght.tagBeU32, into: &dup); Self.putU32(Float(400).bitPattern, into: &dup)
        Self.putU32(wght.tagBeU32, into: &dup); Self.putU32(Float(700).bitPattern, into: &dup)
        XCTAssertNil(NvFontVariationsView.decode(dup))

        var unsorted: [UInt8] = []
        Self.putU32(2, into: &unsorted)
        Self.putU32(wght.tagBeU32, into: &unsorted); Self.putU32(Float(400).bitPattern, into: &unsorted)
        Self.putU32(opsz.tagBeU32, into: &unsorted); Self.putU32(Float(24).bitPattern, into: &unsorted)
        XCTAssertNil(NvFontVariationsView.decode(unsorted))

        var nonAscii: [UInt8] = []
        Self.putU32(1, into: &nonAscii); Self.putU32(0x0061_6263, into: &nonAscii); Self.putU32(Float(1).bitPattern, into: &nonAscii)
        XCTAssertNil(NvFontVariationsView.decode(nonAscii))

        var nanVal: [UInt8] = []
        Self.putU32(1, into: &nanVal); Self.putU32(wght.tagBeU32, into: &nanVal); Self.putU32(Float.nan.bitPattern, into: &nanVal)
        XCTAssertNil(NvFontVariationsView.decode(nanVal))
    }

    func testBackgroundFillWideSolidRoundTripAndRejection() {
        let solid = NvBackgroundFillView.decode(NvBackgroundFillView.encodeSolid(Rgba(packed: 0xFF11_2233)))
        XCTAssertEqual(solid, .solid(Rgba(packed: 0xFF11_2233)))

        let p3 = NvWideColor(r: 1.0, g: 0.25, b: 0.0, a: 0.8, space: .displayP3)
        let enc = NvBackgroundFillView.encodeWideSolid(p3)
        XCTAssertEqual(enc.count, 24)
        XCTAssertEqual(NvBackgroundFillView.decode(enc), .wideSolid(p3))

        let hdr = NvWideColor(r: 2.0, g: 1.5, b: 0.5, a: 1.0, space: .linearSrgb)
        XCTAssertEqual(NvBackgroundFillView.decode(NvBackgroundFillView.encodeWideSolid(hdr)), .wideSolid(hdr))

        // Reject invalid space, -0.0, alpha > 1, NaN, truncated.
        var badSpace = enc; badSpace[4] = 5
        XCTAssertNil(NvBackgroundFillView.decode(badSpace))

        var negZero = enc; negZero[8] = 0; negZero[9] = 0; negZero[10] = 0; negZero[11] = 0x80
        XCTAssertNil(NvBackgroundFillView.decode(negZero))

        var badAlpha: [UInt8] = []
        Self.putU32(3, into: &badAlpha); Self.putU32(1, into: &badAlpha)
        Self.putU32(Float(1).bitPattern, into: &badAlpha); Self.putU32(0, into: &badAlpha)
        Self.putU32(0, into: &badAlpha); Self.putU32(Float(1.5).bitPattern, into: &badAlpha)
        XCTAssertNil(NvBackgroundFillView.decode(badAlpha))

        var nanColor: [UInt8] = []
        Self.putU32(3, into: &nanColor); Self.putU32(1, into: &nanColor)
        Self.putU32(Float.nan.bitPattern, into: &nanColor); Self.putU32(0, into: &nanColor)
        Self.putU32(0, into: &nanColor); Self.putU32(Float(1).bitPattern, into: &nanColor)
        XCTAssertNil(NvBackgroundFillView.decode(nanColor))

        XCTAssertNil(NvBackgroundFillView.decode(Array(enc.prefix(20))))
    }
}
