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

    /// True when `colorRgba` carries a non-zero alpha channel (`alpha == 0` inherits base color).
    public var hasColor: Bool { (colorRgba >> 24) != 0 }

    /// True when `backgroundRgba` carries a non-zero alpha channel (`alpha == 0` omits background).
    public var hasBackground: Bool { (backgroundRgba >> 24) != 0 }

    /// True when at least one visual style attribute is active on this span.
    public var hasStyle: Bool { hasColor || hasBackground || fontWeight != 0 || !flags.isEmpty }
}

/// One clamped UTF-16 `NSRange` paired with its decoded `NvTextInputSpan`.
public struct NvMappedUtf16Span: Equatable, Sendable {
    public let range: NSRange
    public let span: NvTextInputSpan

    public init(range: NSRange, span: NvTextInputSpan) {
        self.range = range
        self.span = span
    }
}

/// Decoded canonical `nv.res.text_input_spans` flat resource plus its 64-bit `xxh64` content hash.
public struct NvTextInputSpans: Equatable, Hashable, Sendable {
    public static let headerWords = NvTextInputSpansPolicy.textInputSpansHeaderWords
    public static let entryWords = NvTextInputSpansPolicy.textInputSpanEntryWords
    public static let maxFontWeight = UInt16(NvTextInputSpansPolicy.maxTextInputSpanFontWeight)

    public let contentHash: UInt64
    public let spans: [NvTextInputSpan]

    public init(contentHash: UInt64, spans: [NvTextInputSpan]) {
        self.contentHash = contentHash
        self.spans = spans
    }

    /// Encodes canonical `spans` into little-endian wire bytes with the verified `xxh64` header digest.
    public static func encode(_ spans: [NvTextInputSpan]) -> [UInt8] {
        var words: [UInt32] = []
        words.reserveCapacity(headerWords + spans.count * entryWords)
        words.append(UInt32(spans.count))
        words.append(0)
        words.append(0)
        var hasher = Xxh64Hasher(seed: NvTextInputTables.TextInput.spansResourceKind.value)
        for span in spans {
            let wf = UInt32(span.fontWeight) | (UInt32(span.flags.rawValue) << 16)
            words.append(span.startByte)
            words.append(span.endByte)
            words.append(span.colorRgba)
            words.append(span.backgroundRgba)
            words.append(wf)
            hasher.update(u32: span.startByte)
            hasher.update(u32: span.endByte)
            hasher.update(u32: span.colorRgba)
            hasher.update(u32: span.backgroundRgba)
            hasher.update(u32: wf)
        }
        let digest = hasher.digest()
        words[1] = UInt32(truncatingIfNeeded: digest)
        words[2] = UInt32(truncatingIfNeeded: digest >> 32)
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

    /// Decodes a little-endian `nv.res.text_input_spans` flat resource payload.
    /// Returns `nil` when misaligned, truncated, exceeding `maxTextInputSpans`, failing `xxh64`
    /// verification, unsorted, overlapping, carrying an out-of-range font weight, or setting unknown flags.
    public static func decode(_ bytes: [UInt8]) -> NvTextInputSpans? {
        bytes.withUnsafeBufferPointer { decode($0) }
    }

    /// Decodes from a raw byte buffer without copying the input.
    public static func decode(_ bytes: UnsafeBufferPointer<UInt8>) -> NvTextInputSpans? {
        guard bytes.count >= headerWords * 4, (bytes.count % 4) == 0 else { return nil }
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
        let payloadOffset = headerWords * 4
        var hasher = Xxh64Hasher(seed: NvTextInputTables.TextInput.spansResourceKind.value)
        if bytes.count > payloadOffset {
            let payloadRaw = UnsafeRawBufferPointer(start: base.advanced(by: payloadOffset), count: bytes.count - payloadOffset)
            hasher.update(payloadRaw)
        }
        guard contentHash == hasher.digest() else { return nil }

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

    /// Maps all styled spans onto clamped UTF-16 `NSRange`s of `text` in a single O(S + N) pass,
    /// rounding `startByte` up and `endByte` down to UTF-8 scalar boundaries (matching Rust/C++).
    public func mapToUtf16Ranges(in text: String) -> [NvMappedUtf16Span] {
        Self.mapToUtf16Ranges(text: text, spans: spans)
    }

    /// Single-pass O(S + N) monotonic UTF-8 -> UTF-16 mapper skipping unstyled or empty spans.
    public static func mapToUtf16Ranges(text: String, spans: [NvTextInputSpan]) -> [NvMappedUtf16Span] {
        guard !text.isEmpty, !spans.isEmpty else { return [] }
        let utf8 = text.utf8
        let totalBytes = utf8.count
        var out: [NvMappedUtf16Span] = []
        out.reserveCapacity(spans.count)

        var bytePos = 0
        var utf16Pos = 0
        var idx = utf8.startIndex

        for span in spans {
            guard span.hasStyle, span.startByte < span.endByte else { continue }
            let rawStart = min(Int(clamping: span.startByte), totalBytes)
            let rawEnd = min(Int(clamping: span.endByte), totalBytes)
            guard rawStart < rawEnd else { continue }
            if rawStart < bytePos {
                bytePos = 0
                utf16Pos = 0
                idx = utf8.startIndex
            }
            while bytePos < rawStart && idx < utf8.endIndex {
                let lead = utf8[idx]
                let stepBytes = lead < 0x80 ? 1 : (lead < 0xE0 ? 2 : (lead < 0xF0 ? 3 : 4))
                let stepUtf16 = lead >= 0xF0 ? 2 : 1
                if bytePos + stepBytes > totalBytes { break }
                utf8.formIndex(&idx, offsetBy: stepBytes)
                bytePos += stepBytes
                utf16Pos += stepUtf16
            }
            let startUtf16 = utf16Pos
            guard bytePos < rawEnd else { continue }
            while idx < utf8.endIndex {
                let lead = utf8[idx]
                let stepBytes = lead < 0x80 ? 1 : (lead < 0xE0 ? 2 : (lead < 0xF0 ? 3 : 4))
                let stepUtf16 = lead >= 0xF0 ? 2 : 1
                if bytePos + stepBytes > rawEnd || bytePos + stepBytes > totalBytes { break }
                utf8.formIndex(&idx, offsetBy: stepBytes)
                bytePos += stepBytes
                utf16Pos += stepUtf16
            }
            if utf16Pos > startUtf16 {
                out.append(NvMappedUtf16Span(
                    range: NSRange(location: startUtf16, length: utf16Pos - startUtf16),
                    span: span
                ))
            }
        }
        return out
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
