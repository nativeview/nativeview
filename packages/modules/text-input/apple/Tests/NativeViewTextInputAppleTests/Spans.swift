import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewTextInputApple

private func encodeWordsLE(_ words: [UInt32]) -> [UInt8] {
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

final class NativeViewTextInputSpansTests: XCTestCase {
    func testDecodeCanonicalValidAndRejectsMalformed() {
        let flags: UInt32 = UInt32(NvTextInputSpansPolicy.textInputSpanFlagItalic)
            | UInt32(NvTextInputSpansPolicy.textInputSpanFlagUnderline)
            | UInt32(NvTextInputSpansPolicy.textInputSpanFlagMonospace)
        let color = Rgba.pack(220, 40, 60, 255)
        let bg = Rgba.pack(255, 240, 120, 180)
        let words: [UInt32] = [
            2, 0x1122_3344, 0x5566_7788,
            0, 5, color, bg, 700 | (flags << 16),
            6, 12, 0, 0, 400 | (UInt32(NvTextInputSpansPolicy.textInputSpanFlagStrikethrough) << 16),
        ]
        let decoded = NvTextInputSpans.decode(encodeWordsLE(words))
        XCTAssertNotNil(decoded)
        XCTAssertEqual(decoded?.contentHash, 0x5566_7788_1122_3344)
        XCTAssertEqual(decoded?.spans.count, 2)
        XCTAssertEqual(decoded?.spans[0].startByte, 0)
        XCTAssertEqual(decoded?.spans[0].endByte, 5)
        XCTAssertEqual(decoded?.spans[0].colorRgba, color)
        XCTAssertEqual(decoded?.spans[0].backgroundRgba, bg)
        XCTAssertEqual(decoded?.spans[0].fontWeight, 700)
        XCTAssertEqual(decoded?.spans[0].flags, [.italic, .underline, .monospace])
        XCTAssertEqual(decoded?.spans[1].flags, [.strikethrough])

        // Empty valid payload (count = 0).
        let empty = NvTextInputSpans.decode(encodeWordsLE([0, 0xAAAA, 0xBBBB]))
        XCTAssertEqual(empty?.spans.count, 0)

        // Malformed: misaligned, truncated, count > max, overlapping, start >= end, weight > 1000, unknown flag.
        XCTAssertNil(NvTextInputSpans.decode([0, 1, 2]))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([1, 0, 0])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([UInt32(NvTextInputSpansPolicy.maxTextInputSpans + 1), 0, 0])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([
            2, 0, 0,
            0, 5, 0, 0, 0,
            4, 8, 0, 0, 0,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([
            1, 0, 0,
            5, 5, 0, 0, 0,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([
            1, 0, 0,
            0, 4, 0, 0, 1001,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([
            1, 0, 0,
            0, 4, 0, 0, (1 << 4) << 16,
        ])))
    }

    func testClampUtf8ToUtf16RangeMultibyteAndSurrogates() {
        // "Hi 👋 世界"
        // UTF-8 bytes: H(0) i(1) ' '(2) 👋(3..7) ' '(7) 世(8..11) 界(11..14)
        // UTF-16 units: H(0) i(1) ' '(2) 👋(3..5) ' '(5) 世(6) 界(7)
        let text = "Hi 👋 世界"
        XCTAssertEqual(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 0, endByte: 2), NSRange(location: 0, length: 2))
        XCTAssertEqual(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 3, endByte: 7), NSRange(location: 3, length: 2))
        XCTAssertEqual(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 8, endByte: 14), NSRange(location: 6, length: 2))

        // Mid-emoji byte offsets clamp safely to inner scalar boundaries (empty when inside one emoji).
        XCTAssertNil(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 4, endByte: 6))
        // Start mid-emoji (4) -> advances to byte 7 (' '); end past length (999) -> clamps to byte 14.
        XCTAssertEqual(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 4, endByte: 999), NSRange(location: 5, length: 3))
        // End mid-CJK (10) -> retracts to byte 8 (start of 世); start=7 (' ') -> length 1.
        XCTAssertEqual(NvTextInputSpans.clampToUtf16Range(text: text, startByte: 7, endByte: 10), NSRange(location: 5, length: 1))
        XCTAssertNil(NvTextInputSpans.clampToUtf16Range(text: "", startByte: 0, endByte: 4))
    }
}
