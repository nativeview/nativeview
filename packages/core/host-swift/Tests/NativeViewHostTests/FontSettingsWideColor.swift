import XCTest
@testable import NativeViewHost

final class FontSettingsWideColorTests: XCTestCase {
    private static func putU32(_ v: UInt32, into out: inout [UInt8]) {
        out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
        out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
    }

    func testFontVariationsRoundTripCanonicalizationAndRejection() {
        let wght = NvOpenTypeSetting(tag: "wght", value: 650)!
        let opsz = NvOpenTypeSetting(tag: "opsz", value: 24)!
        let slnt = NvOpenTypeSetting(tag: "slnt", value: -0.0)!
        XCTAssertEqual(wght.tagBeU32, 0x7767_6874)
        XCTAssertEqual(wght.tagString, "wght")
        XCTAssertEqual(slnt.value.bitPattern, 0)
        XCTAssertNil(NvOpenTypeSetting(tag: "wgt", value: 400))
        XCTAssertNil(NvOpenTypeSetting(tagBeU32: 0x1F61_6263, value: 1))

        let encoded = NvFontSettingsView.encode([
            NvOpenTypeSetting(tag: "wght", value: 400)!,
            opsz,
            wght,
            slnt,
        ])
        guard let decoded = NvFontSettingsView.decode(encoded) else {
            return XCTFail("expected valid font_variations decode")
        }
        XCTAssertEqual(decoded.count, 3)
        XCTAssertEqual(decoded.settings, [opsz, slnt, wght])
        XCTAssertEqual(decoded.toCssString(), "\"opsz\" 24, \"slnt\" 0, \"wght\" 650")

        // Empty list -> "normal".
        let emptyEnc = NvFontSettingsView.encode([])
        XCTAssertEqual(emptyEnc.count, 4)
        let emptyDec = NvFontSettingsView.decode(emptyEnc)
        XCTAssertEqual(emptyDec?.isEmpty, true)
        XCTAssertEqual(emptyDec?.toCssString(), "normal")

        // CSS escaping for `"` and `\`.
        let tricky = NvOpenTypeSetting(tag: "a\"\\z", value: 1)!
        let trickyView = NvFontSettingsView.decode(NvFontSettingsView.encode([tricky]))
        XCTAssertEqual(trickyView?.toCssString(), "\"a\\\"\\\\z\" 1")

        // Reject malformed wire payloads.
        XCTAssertNil(NvFontSettingsView.decode([]))
        XCTAssertNil(NvFontSettingsView.decode([1, 0, 0]))
        var negZero: [UInt8] = []
        Self.putU32(1, into: &negZero); Self.putU32(slnt.tagBeU32, into: &negZero); Self.putU32(0x8000_0000, into: &negZero)
        XCTAssertNil(NvFontSettingsView.decode(negZero))

        var dup: [UInt8] = []
        Self.putU32(2, into: &dup)
        Self.putU32(wght.tagBeU32, into: &dup); Self.putU32(Float(400).bitPattern, into: &dup)
        Self.putU32(wght.tagBeU32, into: &dup); Self.putU32(Float(700).bitPattern, into: &dup)
        XCTAssertNil(NvFontSettingsView.decode(dup))

        var unsorted: [UInt8] = []
        Self.putU32(2, into: &unsorted)
        Self.putU32(wght.tagBeU32, into: &unsorted); Self.putU32(Float(400).bitPattern, into: &unsorted)
        Self.putU32(opsz.tagBeU32, into: &unsorted); Self.putU32(Float(24).bitPattern, into: &unsorted)
        XCTAssertNil(NvFontSettingsView.decode(unsorted))

        var nonAscii: [UInt8] = []
        Self.putU32(1, into: &nonAscii); Self.putU32(0x0061_6263, into: &nonAscii); Self.putU32(Float(1).bitPattern, into: &nonAscii)
        XCTAssertNil(NvFontSettingsView.decode(nonAscii))

        var nanVal: [UInt8] = []
        Self.putU32(1, into: &nanVal); Self.putU32(wght.tagBeU32, into: &nanVal); Self.putU32(Float.nan.bitPattern, into: &nanVal)
        XCTAssertNil(NvFontSettingsView.decode(nanVal))
    }

    func testFontFeaturesShareTheWireFormatAndRequireIntegralValues() {
        let tnum = NvOpenTypeSetting(tag: "tnum", value: 1)!
        let ss01 = NvOpenTypeSetting(tag: "ss01", value: 1)!
        let cv02 = NvOpenTypeSetting(tag: "cv02", value: 3)!
        let encoded = NvFontSettingsView.encode([tnum, ss01, cv02])
        guard let view = NvFontSettingsView.decode(encoded, features: true) else {
            return XCTFail("expected valid font_features decode")
        }
        XCTAssertEqual(view.settings, [cv02, ss01, tnum])
        XCTAssertEqual(view.toCssString(), "\"cv02\" 3, \"ss01\" 1, \"tnum\" 1")
        XCTAssertNotEqual(NvFontSettingsView.featuresKind, NvFontSettingsView.variationsKind)
        for bad: Float in [1.5, -1, 65536] {
            let payload = NvFontSettingsView.encode([NvOpenTypeSetting(tag: "tnum", value: bad)!])
            XCTAssertNotNil(NvFontSettingsView.decode(payload), "axis payloads accept \(bad)")
            XCTAssertNil(NvFontSettingsView.decode(payload, features: true), "feature payloads reject \(bad)")
        }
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

    func testTextResRoundTripZeroCopyAndRejection() {
        for s in ["", "a", "ab", "abc", "abcd", "JetBrains Mono, monospace", "日本語🚀"] {
            guard let enc = NvTextRes.encode(s) else {
                return XCTFail("encode failed for \(s)")
            }
            XCTAssertEqual(enc.count & 3, 0)
            XCTAssertEqual(NvTextRes.decode(enc), s)
            enc.withUnsafeBytes { raw in
                let slice = NvTextRes.decodeBytes(raw)
                XCTAssertNotNil(slice)
                if !s.isEmpty {
                    XCTAssertEqual(slice?.baseAddress, raw.baseAddress?.advanced(by: 4))
                }
            }
        }
        XCTAssertNil(NvTextRes.decode([]))
        XCTAssertNil(NvTextRes.decode([1, 0, 0, 0, 0x61]))
        XCTAssertNil(NvTextRes.decode([8, 0, 0, 0, 0x61, 0x62, 0x63, 0x64]))
        XCTAssertNil(NvTextRes.decode([0, 0, 0, 0, 0, 0, 0, 0]))
        XCTAssertNil(NvTextRes.decode([1, 0, 0, 0, 0x61, 0xFF, 0, 0]))
        XCTAssertNil(NvTextRes.decode([1, 0, 0, 0, 0x80, 0, 0, 0]))
        XCTAssertNil(NvTextRes.decode([2, 0, 0, 0, 0xC0, 0xAF, 0, 0]))
        var huge = [UInt8](repeating: 0x61, count: 4 + NvTextRes.maxBytes + 4)
        let over = UInt32(NvTextRes.maxBytes + 1)
        huge[0] = UInt8(over & 0xFF); huge[1] = UInt8((over >> 8) & 0xFF)
        huge[2] = UInt8((over >> 16) & 0xFF); huge[3] = UInt8((over >> 24) & 0xFF)
        XCTAssertNil(NvTextRes.decode(huge))
    }
}
