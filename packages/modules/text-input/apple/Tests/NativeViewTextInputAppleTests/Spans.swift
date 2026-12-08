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

private func encodeWordsLEWithHash(_ count: UInt32, _ payloadWords: [UInt32]) -> [UInt8] {
    var hasher = Xxh64Hasher(seed: NvTextInputTables.TextInput.spansResourceKind.value)
    for w in payloadWords { hasher.update(u32: w) }
    let digest = hasher.digest()
    var words: [UInt32] = [
        count,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: payloadWords)
    return encodeWordsLE(words)
}

final class NativeViewTextInputSpansTests: XCTestCase {
    func testDecodeCanonicalValidAndRejectsMalformed() {
        let color = Rgba.pack(220, 40, 60, 255)
        let bg = Rgba.pack(255, 240, 120, 180)
        let encoded = NvTextInputSpans.encode([
            NvTextInputSpan(
                startByte: 0, endByte: 5,
                colorRgba: color, backgroundRgba: bg,
                fontWeight: 700, flags: [.italic, .underline, .monospace]
            ),
            NvTextInputSpan(
                startByte: 6, endByte: 12,
                colorRgba: 0, backgroundRgba: 0,
                fontWeight: 400, flags: [.strikethrough]
            ),
        ])
        let decoded = NvTextInputSpans.decode(encoded)
        XCTAssertNotNil(decoded)
        XCTAssertEqual(decoded?.spans.count, 2)
        XCTAssertEqual(decoded?.spans[0].startByte, 0)
        XCTAssertEqual(decoded?.spans[0].endByte, 5)
        XCTAssertEqual(decoded?.spans[0].colorRgba, color)
        XCTAssertEqual(decoded?.spans[0].backgroundRgba, bg)
        XCTAssertEqual(decoded?.spans[0].fontWeight, 700)
        XCTAssertEqual(decoded?.spans[0].flags, [.italic, .underline, .monospace])
        XCTAssertEqual(decoded?.spans[1].flags, [.strikethrough])

        // Tampered xxh64 header digest MUST be rejected (#5).
        var tampered = encoded
        tampered[4] ^= 0x01
        XCTAssertNil(NvTextInputSpans.decode(tampered))

        // Alpha == 0 with non-zero RGB must report hasColor/hasBackground == false (#5).
        let transparentRgb = NvTextInputSpan(
            startByte: 0, endByte: 3, colorRgba: 0x0011_2233, backgroundRgba: 0x00AA_BBCC
        )
        XCTAssertFalse(transparentRgb.hasColor)
        XCTAssertFalse(transparentRgb.hasBackground)
        XCTAssertFalse(transparentRgb.hasStyle)

        // Empty valid payload (count = 0) with valid xxh64 digest.
        let empty = NvTextInputSpans.decode(NvTextInputSpans.encode([]))
        XCTAssertEqual(empty?.spans.count, 0)
        // Empty payload with wrong digest is rejected.
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([0, 0xAAAA, 0xBBBB])))

        // Malformed: misaligned, truncated, count > max, overlapping, start >= end, weight > 1000, unknown flag.
        XCTAssertNil(NvTextInputSpans.decode([0, 1, 2]))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([1, 0, 0])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLE([UInt32(NvTextInputSpansPolicy.maxTextInputSpans + 1), 0, 0])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLEWithHash(2, [
            0, 5, 0, 0, 0,
            4, 8, 0, 0, 0,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLEWithHash(1, [
            5, 5, 0, 0, 0,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLEWithHash(1, [
            0, 4, 0, 0, 1001,
        ])))
        XCTAssertNil(NvTextInputSpans.decode(encodeWordsLEWithHash(1, [
            0, 4, 0, 0, (1 << 4) << 16,
        ])))
    }

    func testClampAndSinglePassMapToUtf16RangesMultibyteAndSurrogates() {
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

        // Single-pass O(S + N) `mapToUtf16Ranges` matches `clampToUtf16Range` and skips unstyled/empty spans (#7).
        let spans = [
            NvTextInputSpan(startByte: 0, endByte: 2, fontWeight: 700),
            NvTextInputSpan(startByte: 3, endByte: 7, colorRgba: Rgba.pack(220, 40, 60, 255)),
            NvTextInputSpan(startByte: 7, endByte: 8, colorRgba: 0x00FF_0000),  // alpha==0 unstyled -> skipped
            NvTextInputSpan(startByte: 8, endByte: 14, flags: [.underline]),
        ]
        let mapped = NvTextInputSpans.mapToUtf16Ranges(text: text, spans: spans)
        XCTAssertEqual(mapped.map(\.range), [
            NSRange(location: 0, length: 2),
            NSRange(location: 3, length: 2),
            NSRange(location: 6, length: 2),
        ])
        // Mid-emoji/mid-CJK clamping in single-pass mapper.
        let edgeMapped = NvTextInputSpans.mapToUtf16Ranges(text: text, spans: [
            NvTextInputSpan(startByte: 4, endByte: 6, flags: [.italic]),
            NvTextInputSpan(startByte: 7, endByte: 10, flags: [.underline]),
            NvTextInputSpan(startByte: 11, endByte: 999, flags: [.monospace]),
        ])
        XCTAssertEqual(edgeMapped.map(\.range), [
            NSRange(location: 5, length: 1),
            NSRange(location: 7, length: 1),
        ])
    }
}
