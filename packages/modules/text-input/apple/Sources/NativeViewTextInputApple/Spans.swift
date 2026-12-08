import Foundation
import NativeViewHost

/// Bitflags for one styled range in `nv.res.text_input_spans`, single-sourced from
/// ``NvTextInputSpansPolicy``.
public struct NvTextInputSpanFlags: OptionSet, Equatable, Hashable, Sendable {
    public let rawValue: UInt16

    public init(rawValue: UInt16) {
        self.rawValue = rawValue
    }

    public static let italic = NvTextInputSpanFlags(rawValue: UInt16(NvTextInputSpansPolicy.textInputSpanFlagItalic))
    public static let underline = NvTextInputSpanFlags(rawValue: UInt16(NvTextInputSpansPolicy.textInputSpanFlagUnderline))
    public static let strikethrough = NvTextInputSpanFlags(rawValue: UInt16(NvTextInputSpansPolicy.textInputSpanFlagStrikethrough))
    public static let monospace = NvTextInputSpanFlags(rawValue: UInt16(NvTextInputSpansPolicy.textInputSpanFlagMonospace))

    public static let knownMask: UInt16 =
        italic.rawValue | underline.rawValue | strikethrough.rawValue | monospace.rawValue
}

/// One decoded styled UTF-8 byte range inside `nv.res.text_input_spans`.
public struct NvTextInputSpan: Equatable, Hashable, Sendable {
    public let startByte: UInt32
    public let endByte: UInt32
    public let colorRgba: UInt32
    public let backgroundRgba: UInt32
    public let fontWeight: UInt16
    public let flags: NvTextInputSpanFlags

    public init(
        startByte: UInt32,
        endByte: UInt32,
        colorRgba: UInt32 = 0,
        backgroundRgba: UInt32 = 0,
        fontWeight: UInt16 = 0,
        flags: NvTextInputSpanFlags = []
    ) {
        self.startByte = startByte
        self.endByte = endByte
        self.colorRgba = colorRgba
        self.backgroundRgba = backgroundRgba
        self.fontWeight = fontWeight
        self.flags = flags
    }
}

/// Decoded canonical `nv.res.text_input_spans` flat resource plus its 64-bit `xxh64` content hash.
public struct NvTextInputSpans: Equatable, Hashable, Sendable {
    public static let headerWords = 3
    public static let entryWords = 5
    public static let maxFontWeight: UInt16 = 1_000

    public let contentHash: UInt64
    public let spans: [NvTextInputSpan]

    public init(contentHash: UInt64, spans: [NvTextInputSpan]) {
        self.contentHash = contentHash
        self.spans = spans
    }

    /// Decodes a little-endian `nv.res.text_input_spans` flat resource payload.
    /// Returns `nil` when misaligned, truncated, exceeding `maxTextInputSpans`, unsorted,
    /// overlapping, carrying an out-of-range font weight, or setting unknown flag bits.
    public static func decode(_ bytes: [UInt8]) -> NvTextInputSpans? {
        bytes.withUnsafeBufferPointer { decode($0) }
    }

    /// Decodes from a raw byte buffer without copying the input.
    public static func decode(_ bytes: UnsafeBufferPointer<UInt8>) -> NvTextInputSpans? {
        guard bytes.count >= headerWords * 4, (bytes.count & 3) == 0 else { return nil }
        guard let base = bytes.baseAddress else { return nil }

        func readU32(_ wordIndex: Int) -> UInt32 {
            let offset = wordIndex * 4
            return UInt32(base[offset])
                | (UInt32(base[offset + 1]) << 8)
                | (UInt32(base[offset + 2]) << 16)
                | (UInt32(base[offset + 3]) << 24)
        }

        let countU32 = readU32(0)
        // Validate in UInt32 before Int conversion so 32-bit targets (watchOS) cannot overflow.
        guard countU32 <= UInt32(NvTextInputSpansPolicy.maxTextInputSpans) else { return nil }
        let count = Int(countU32)
        let totalWords = bytes.count / 4
        guard totalWords == headerWords + count * entryWords else { return nil }

        let contentHash = UInt64(readU32(1)) | (UInt64(readU32(2)) << 32)
        var spans: [NvTextInputSpan] = []
        spans.reserveCapacity(count)

        var prevEnd: UInt32 = 0
        for i in 0..<count {
            let w = headerWords + i * entryWords
            let startByte = readU32(w)
            let endByte = readU32(w + 1)
            let colorRgba = readU32(w + 2)
            let backgroundRgba = readU32(w + 3)
            let wf = readU32(w + 4)
            let fontWeight = UInt16(wf & 0xFFFF)
            let rawFlags = UInt16(wf >> 16)

            guard startByte < endByte else { return nil }
            if i > 0, startByte < prevEnd { return nil }
            guard fontWeight <= maxFontWeight else { return nil }
            guard (rawFlags & ~NvTextInputSpanFlags.knownMask) == 0 else { return nil }

            spans.append(NvTextInputSpan(
                startByte: startByte,
                endByte: endByte,
                colorRgba: colorRgba,
                backgroundRgba: backgroundRgba,
                fontWeight: fontWeight,
                flags: NvTextInputSpanFlags(rawValue: rawFlags)
            ))
            prevEnd = endByte
        }
        return NvTextInputSpans(contentHash: contentHash, spans: spans)
    }

    /// Clamps a UTF-8 byte range `[startByte, endByte)` to valid UTF-8 scalar boundaries inside
    /// `text` (matching Rust `clamp_span_to_text`) and converts it to a UTF-16 `NSRange`.
    public static func clampToUtf16Range(text: String, startByte: UInt32, endByte: UInt32) -> NSRange? {
        let utf8 = text.utf8
        let totalBytes = utf8.count
        guard totalBytes > 0, startByte < endByte else { return nil }

        let rawStart = min(Int(clamping: startByte), totalBytes)
        let rawEnd = min(Int(clamping: endByte), totalBytes)
        guard rawStart < rawEnd else { return nil }

        // Advance start forward and retract end backward past UTF-8 continuation bytes (10xxxxxx).
        var start = rawStart
        var end = rawEnd
        let startIdxRaw = utf8.index(utf8.startIndex, offsetBy: start)
        var sIdx = startIdxRaw
        while start < end && (utf8[sIdx] & 0xC0) == 0x80 {
            utf8.formIndex(after: &sIdx)
            start += 1
        }
        var eIdx = utf8.index(utf8.startIndex, offsetBy: end)
        while end > start {
            if end < totalBytes && (utf8[eIdx] & 0xC0) == 0x80 {
                utf8.formIndex(before: &eIdx)
                end -= 1
            } else {
                break
            }
        }
        guard start < end else { return nil }

        guard let scalarStart = String.Index(sIdx, within: text),
              let scalarEnd = String.Index(eIdx, within: text),
              scalarStart < scalarEnd
        else { return nil }

        let utf16Start = text.utf16.distance(from: text.utf16.startIndex, to: scalarStart)
        let utf16End = text.utf16.distance(from: text.utf16.startIndex, to: scalarEnd)
        guard utf16End > utf16Start else { return nil }
        return NSRange(location: utf16Start, length: utf16End - utf16Start)
    }
}
