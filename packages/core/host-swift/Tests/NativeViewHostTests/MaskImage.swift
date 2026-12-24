import Testing
@testable import NativeViewHost

@Suite("MaskImage")
struct MaskImageTests {
    private func makeHdr(_ tag: UInt32, _ mode: UInt32) -> UInt32 {
        (tag & nvMaskImageTagMask) | ((mode << nvMaskImageModeShift) & nvMaskImageModeMask)
    }

    private func toBytes(_ words: [UInt32]) -> [UInt8] {
        var out = [UInt8](repeating: 0, count: words.count * 4)
        for (i, w) in words.enumerated() {
            out[i * 4] = UInt8(w & 0xFF)
            out[i * 4 + 1] = UInt8((w >> 8) & 0xFF)
            out[i * 4 + 2] = UInt8((w >> 16) & 0xFF)
            out[i * 4 + 3] = UInt8((w >> 24) & 0xFF)
        }
        return out
    }

    private func encodeImage(_ mode: UInt32, _ uri: String, padByte: UInt8 = 0) -> [UInt8] {
        let utf8 = Array(uri.utf8)
        let uriWords = (utf8.count + 3) / 4
        var out = [UInt8](repeating: padByte, count: (Int(nvMaskImageImageHdrWords) + uriWords) * 4)
        let hdr = makeHdr(nvMaskImageTagImage, mode)
        let len = UInt32(utf8.count)
        for i in 0..<4 {
            out[i] = UInt8((hdr >> (i * 8)) & 0xFF)
            out[4 + i] = UInt8((len >> (i * 8)) & 0xFF)
        }
        for i in 0..<utf8.count { out[8 + i] = utf8[i] }
        return out
    }

    @Test("decodes valid linear, radial, conic, and image masks")
    func validMasks() {
        let lin = nvDecodeMaskImage(toBytes([
            makeHdr(nvMaskImageTagLinear, nvMaskModeAlpha),
            Float(180.0).bitPattern, 2,
            Float(0.25).bitPattern, 0xFF000000,
            Float(1.0).bitPattern, 0x00000000,
        ]))
        #expect(lin == NvMaskImage(mode: .alpha, kind: .linear(angleDeg: 180.0, stops: [
            NvMaskStop(offset: 0.25, color: Rgba(packed: 0xFF000000)),
            NvMaskStop(offset: 1.0, color: Rgba(packed: 0x00000000)),
        ])))

        let rad = nvDecodeMaskImage(toBytes([
            makeHdr(nvMaskImageTagRadial, nvMaskModeLuminance),
            Float(0.5).bitPattern, Float(0.25).bitPattern, Float(1.2).bitPattern, Float(0.8).bitPattern, 2,
            Float(0.0).bitPattern, 0xFFFFFFFF,
            Float(1.0).bitPattern, 0xFF000000,
        ]))
        #expect(rad?.isLuminance == true)

        let con = nvDecodeMaskImage(toBytes([
            makeHdr(nvMaskImageTagConic, nvMaskModeAlpha),
            Float(-0.25).bitPattern, Float(1.5).bitPattern, Float(1.57).bitPattern, 2,
            Float(0.0).bitPattern, 0xFF000000,
            Float(0.5).bitPattern, 0x00000000,
        ]))
        #expect(con != nil)

        let img = nvDecodeMaskImage(encodeImage(nvMaskModeLuminance, "data:image/svg+xml;base64,PHN2Zz4="))
        #expect(img == NvMaskImage(mode: .luminance, kind: .image(uri: "data:image/svg+xml;base64,PHN2Zz4=")))
        #expect(NvBlendMode.allCases.count == 17)
    }

    @Test("rejects malformed and adversarial mask payloads")
    func rejectsMalformed() {
        #expect(nvDecodeMaskImage([]) == nil)
        #expect(nvDecodeMaskImage([1, 0, 0, 0, 0]) == nil)
        #expect(nvDecodeMaskImage(toBytes([0x00010000 | makeHdr(nvMaskImageTagLinear, 0), 0, 2, 0, 0, Float(1).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 2), 0, 2, 0, 0, Float(1).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(9, 0), 0, 2, 0, 0, Float(1).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 0), Float.nan.bitPattern, 2, 0, 0, Float(1).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagRadial, 0), Float(0.5).bitPattern, Float(0.5).bitPattern, Float(-0.1).bitPattern, Float(1).bitPattern, 2, 0, 0, Float(1).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 0), 0, 1, 0, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 0), 0, 4097])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 0), 0, 2, Float(0.7).bitPattern, 0, Float(0.3).bitPattern, 0])) == nil)
        #expect(nvDecodeMaskImage(toBytes([makeHdr(nvMaskImageTagLinear, 0), 0, 2, 0, 0, Float(1).bitPattern, 0, 0])) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "abc", padByte: 0xFF)) == nil)
        var badUtf8 = encodeImage(0, "abcd")
        badUtf8[8] = 0xFF
        #expect(nvDecodeMaskImage(badUtf8) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "/a)b.svg")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "  JaVaScRiPt:alert(1)")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "</style>")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "\u{FEFF}javascript:alert(1)")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "  \u{FEFF}/mask.png")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "\u{00A0}javascript:alert(1)")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "   ")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "data:text/html,<script>alert(1)</script>")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "  DATA: text/html;base64,PHNjcmlwdD4=")) == nil)
        #expect(nvDecodeMaskImage(encodeImage(0, "data:application/xhtml+xml,<svg/>")) == nil)
    }
}
