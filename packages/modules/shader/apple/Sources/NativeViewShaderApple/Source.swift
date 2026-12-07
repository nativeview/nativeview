import Foundation
import NativeViewHost

/// Target shading language matching Rust `nativeview_shader::ShaderLanguage`.
public enum NvShaderLanguage: UInt8, Hashable, Sendable, CaseIterable {
    case sksl = 1
    case glslEs300 = 2
    case wgsl = 3
    case msl = 4
}

/// Zero-copy validated view over a canonical `nv.res.shader_source` flat resource buffer.
///
/// Binary layout matching Rust `ShaderSource::write_words` / `ShaderSource::validate`:
/// `[content_hash_lo, content_hash_hi, mask, len_sksl, len_glsl, len_wgsl, len_msl, utf8_padded...]`.
public struct NvShaderSourceView {
    public static let maxSourceBytes = NvShaderPolicy.maxShaderSourceBytes

    public static let bitSksl: UInt32 = 1 << 0
    public static let bitGlslEs300: UInt32 = 1 << 1
    public static let bitWgsl: UInt32 = 1 << 2
    public static let bitMsl: UInt32 = 1 << 3
    private static let allLangMask: UInt32 = bitSksl | bitGlslEs300 | bitWgsl | bitMsl

    public let rawBytes: UnsafeRawBufferPointer
    public let contentHash: UInt64
    public let mask: UInt32

    private let ranges: (Range<Int>, Range<Int>, Range<Int>, Range<Int>)

    @inline(__always)
    private static func loadWord(_ raw: UnsafeRawBufferPointer, _ wordIndex: Int) -> UInt32 {
        UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: wordIndex &<< 2, as: UInt32.self))
    }

    @inline(__always)
    private static func isIdentByte(_ b: UInt8) -> Bool {
        (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) || (b >= 0x30 && b <= 0x39) || b == 0x5F
    }

    @inline(__always)
    private static func isDisallowedControl(_ b: UInt8) -> Bool {
        b == 0 || (b < 0x20 && b != 0x0A && b != 0x0D && b != 0x09) || b == 0x7F
    }

    private static func matchesIdentToken(_ bytes: UnsafeRawBufferPointer, at i: Int, _ token: StaticString) -> Bool {
        let count = token.utf8CodeUnitCount
        guard i + count <= bytes.count else { return false }
        let beforeOk = i == 0 || !isIdentByte(bytes[i - 1])
        guard beforeOk else { return false }
        let afterOk = (i + count == bytes.count) || !isIdentByte(bytes[i + count])
        guard afterOk else { return false }
        return token.withUTF8Buffer { tok in
            for k in 0..<count where bytes[i + k] != tok[k] {
                return false
            }
            return true
        }
    }

    private static func matchesWgslFragmentAttr(_ bytes: UnsafeRawBufferPointer, at i: Int) -> Bool {
        guard i < bytes.count, bytes[i] == 0x40 /* '@' */ else { return false }
        var j = i + 1
        while j < bytes.count {
            let b = bytes[j]
            if b == 0x20 || b == 0x09 || b == 0x0D || b == 0x0A { j += 1 } else { break }
        }
        return matchesIdentToken(bytes, at: j, "fragment")
    }

    private static func matchesMslStitchableAttr(_ bytes: UnsafeRawBufferPointer, at i: Int) -> Bool {
        guard i + 2 <= bytes.count, bytes[i] == 0x5B, bytes[i + 1] == 0x5B else { return false }
        var j = i + 2
        while j < bytes.count {
            let b = bytes[j]
            if b == 0x20 || b == 0x09 || b == 0x0D || b == 0x0A { j += 1 } else { break }
        }
        let word: StaticString = "stitchable"
        let wordLen = word.utf8CodeUnitCount
        guard j + wordLen <= bytes.count else { return false }
        let matched = word.withUTF8Buffer { tok -> Bool in
            for k in 0..<wordLen where bytes[j + k] != tok[k] { return false }
            return true
        }
        guard matched else { return false }
        j += wordLen
        while j < bytes.count {
            let b = bytes[j]
            if b == 0x20 || b == 0x09 || b == 0x0D || b == 0x0A { j += 1 } else { break }
        }
        return j + 2 <= bytes.count && bytes[j] == 0x5D && bytes[j + 1] == 0x5D
    }

    /// Validates a single UTF-8 shader source byte slice matching Rust `validate_shader_text`.
    public static func validateShaderBytes(_ bytes: UnsafeRawBufferPointer, language: NvShaderLanguage) -> Bool {
        guard !bytes.isEmpty, bytes.count <= maxSourceBytes else { return false }
        guard isValidUTF8(bytes) else { return false }

        var hasNonWhitespace = false
        var i = 0
        var parenDepth = 0
        var braceDepth = 0
        var inLineComment = false
        var blockDepth = 0
        var hasEntry = false
        let n = bytes.count

        while i < n {
            let b = bytes[i]
            if isDisallowedControl(b) { return false }
            if b != 0x20 && b != 0x09 && b != 0x0A && b != 0x0D { hasNonWhitespace = true }

            if inLineComment {
                if b == 0x0A { inLineComment = false }
                i += 1
                continue
            }
            if blockDepth > 0 {
                if language == .wgsl, b == 0x2F, i + 1 < n, bytes[i + 1] == 0x2A {
                    blockDepth += 1
                    i += 2
                    continue
                }
                if b == 0x2A, i + 1 < n, bytes[i + 1] == 0x2F {
                    blockDepth -= 1
                    i += 2
                    continue
                }
                i += 1
                continue
            }
            if b == 0x2F, i + 1 < n {
                if bytes[i + 1] == 0x2F {
                    inLineComment = true
                    i += 2
                    continue
                }
                if bytes[i + 1] == 0x2A {
                    blockDepth = 1
                    i += 2
                    continue
                }
            }

            switch b {
            case 0x28: parenDepth += 1
            case 0x29:
                parenDepth -= 1
                if parenDepth < 0 { return false }
            case 0x7B: braceDepth += 1
            case 0x7D:
                braceDepth -= 1
                if braceDepth < 0 { return false }
            default: break
            }

            if !hasEntry {
                switch language {
                case .sksl, .glslEs300:
                    if b == 0x6D /* 'm' */ { hasEntry = matchesIdentToken(bytes, at: i, "main") }
                case .wgsl:
                    if b == 0x40 /* '@' */ { hasEntry = matchesWgslFragmentAttr(bytes, at: i) }
                case .msl:
                    if b == 0x5B /* '[' */ {
                        hasEntry = matchesMslStitchableAttr(bytes, at: i)
                    } else if b == 0x66 /* 'f' */ {
                        hasEntry = matchesIdentToken(bytes, at: i, "fragment")
                    }
                }
            }
            i += 1
        }
        return hasNonWhitespace && blockDepth == 0 && parenDepth == 0 && braceDepth == 0 && hasEntry
    }

    private static func isValidUTF8(_ bytes: UnsafeRawBufferPointer) -> Bool {
        var i = 0
        let n = bytes.count
        while i < n {
            let b0 = bytes[i]
            if b0 < 0x80 {
                i += 1
            } else if b0 >= 0xC2 && b0 <= 0xDF {
                guard i + 1 < n, (bytes[i + 1] & 0xC0) == 0x80 else { return false }
                i += 2
            } else if b0 >= 0xE0 && b0 <= 0xEF {
                guard i + 2 < n else { return false }
                let b1 = bytes[i + 1], b2 = bytes[i + 2]
                guard (b1 & 0xC0) == 0x80, (b2 & 0xC0) == 0x80 else { return false }
                if b0 == 0xE0 && b1 < 0xA0 { return false }
                if b0 == 0xED && b1 >= 0xA0 { return false }
                i += 3
            } else if b0 >= 0xF0 && b0 <= 0xF4 {
                guard i + 3 < n else { return false }
                let b1 = bytes[i + 1], b2 = bytes[i + 2], b3 = bytes[i + 3]
                guard (b1 & 0xC0) == 0x80, (b2 & 0xC0) == 0x80, (b3 & 0xC0) == 0x80 else { return false }
                if b0 == 0xF0 && b1 < 0x90 { return false }
                if b0 == 0xF4 && b1 >= 0x90 { return false }
                i += 4
            } else {
                return false
            }
        }
        return true
    }

    /// Validates `bytes` with zero heap allocations and returns a borrowed view, or `nil` on any violation.
    public init?(bytes: UnsafeRawBufferPointer) {
        guard bytes.count >= 28, (bytes.count & 3) == 0 else { return nil }
        let wordCount = bytes.count >> 2
        let langMask = Self.loadWord(bytes, 2)
        guard langMask != 0, (langMask & ~Self.allLangMask) == 0 else { return nil }

        let maxSourceU32 = UInt32(Self.maxSourceBytes)
        let w0 = Self.loadWord(bytes, 3)
        let w1 = Self.loadWord(bytes, 4)
        let w2 = Self.loadWord(bytes, 5)
        let w3 = Self.loadWord(bytes, 6)
        guard w0 <= maxSourceU32, w1 <= maxSourceU32, w2 <= maxSourceU32, w3 <= maxSourceU32 else { return nil }
        let l0 = Int(w0)
        let l1 = Int(w1)
        let l2 = Int(w2)
        let l3 = Int(w3)

        let totalBytes = l0 + l1 + l2 + l3
        let payloadWords = (totalBytes + 3) >> 2
        guard wordCount == 7 + payloadWords else { return nil }

        let rem = totalBytes & 3
        if rem != 0 {
            let padMask = ~((UInt32(1) << UInt32(rem * 8)) - 1)
            if (Self.loadWord(bytes, wordCount - 1) & padMask) != 0 { return nil }
        }

        let base = 28
        let r0 = base..<(base + l0)
        let r1 = r0.upperBound..<(r0.upperBound + l1)
        let r2 = r1.upperBound..<(r1.upperBound + l2)
        let r3 = r2.upperBound..<(r2.upperBound + l3)

        let targets: [(UInt32, NvShaderLanguage, Range<Int>)] = [
            (Self.bitSksl, .sksl, r0),
            (Self.bitGlslEs300, .glslEs300, r1),
            (Self.bitWgsl, .wgsl, r2),
            (Self.bitMsl, .msl, r3),
        ]
        for (bit, lang, range) in targets {
            let slice = UnsafeRawBufferPointer(rebasing: bytes[range])
            if (langMask & bit) != 0 {
                guard Self.validateShaderBytes(slice, language: lang) else { return nil }
            } else {
                guard slice.isEmpty else { return nil }
            }
        }

        let storedHash = UInt64(Self.loadWord(bytes, 0)) | (UInt64(Self.loadWord(bytes, 1)) << 32)
        var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.sourceResourceKind.value)
        hasher.update(UnsafeRawBufferPointer(rebasing: bytes[8..<bytes.count]))
        guard hasher.digest() == storedHash else { return nil }

        self.rawBytes = bytes
        self.contentHash = storedHash
        self.mask = langMask
        self.ranges = (r0, r1, r2, r3)
    }

    private func decodeRange(_ bit: UInt32, _ range: Range<Int>) -> String? {
        guard (mask & bit) != 0 else { return nil }
        return String(decoding: UnsafeRawBufferPointer(rebasing: rawBytes[range]), as: UTF8.self)
    }

    public var sksl: String? { decodeRange(Self.bitSksl, ranges.0) }
    public var glslEs300: String? { decodeRange(Self.bitGlslEs300, ranges.1) }
    public var wgsl: String? { decodeRange(Self.bitWgsl, ranges.2) }
    public var msl: String? { decodeRange(Self.bitMsl, ranges.3) }

    public func source(for language: NvShaderLanguage) -> String? {
        switch language {
        case .sksl: return sksl
        case .glslEs300: return glslEs300
        case .wgsl: return wgsl
        case .msl: return msl
        }
    }

    /// Encodes a multi-target shader source bundle matching Rust `ShaderSource::write_words`.
    public static func encode(
        sksl: String? = nil,
        glslEs300: String? = nil,
        wgsl: String? = nil,
        msl: String? = nil
    ) -> [UInt8]? {
        var mask: UInt32 = 0
        let pairs: [(UInt32, NvShaderLanguage, String?)] = [
            (bitSksl, .sksl, sksl),
            (bitGlslEs300, .glslEs300, glslEs300),
            (bitWgsl, .wgsl, wgsl),
            (bitMsl, .msl, msl),
        ]
        var utf8Parts: [[UInt8]] = []
        utf8Parts.reserveCapacity(4)
        for (bit, lang, maybeText) in pairs {
            if let text = maybeText {
                let raw = Array(text.utf8)
                let ok = raw.withUnsafeBytes { validateShaderBytes($0, language: lang) }
                guard ok else { return nil }
                mask |= bit
                utf8Parts.append(raw)
            } else {
                utf8Parts.append([])
            }
        }
        guard mask != 0 else { return nil }

        var words: [UInt32] = [
            0, 0, mask,
            UInt32(utf8Parts[0].count),
            UInt32(utf8Parts[1].count),
            UInt32(utf8Parts[2].count),
            UInt32(utf8Parts[3].count),
        ]
        var acc: [UInt8] = [0, 0, 0, 0]
        var fill = 0
        for part in utf8Parts {
            for b in part {
                acc[fill] = b
                fill += 1
                if fill == 4 {
                    words.append(UInt32(acc[0]) | (UInt32(acc[1]) << 8) | (UInt32(acc[2]) << 16) | (UInt32(acc[3]) << 24))
                    acc = [0, 0, 0, 0]
                    fill = 0
                }
            }
        }
        if fill != 0 {
            words.append(UInt32(acc[0]) | (UInt32(acc[1]) << 8) | (UInt32(acc[2]) << 16) | (UInt32(acc[3]) << 24))
        }

        var bytes: [UInt8] = []
        bytes.reserveCapacity(words.count * 4)
        for w in words {
            withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) }
        }
        let digest: UInt64 = bytes.withUnsafeBytes { raw in
            var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.sourceResourceKind.value)
            hasher.update(UnsafeRawBufferPointer(rebasing: raw[8..<raw.count]))
            return hasher.digest()
        }
        let lo = UInt32(truncatingIfNeeded: digest).littleEndian
        let hi = UInt32(truncatingIfNeeded: digest >> 32).littleEndian
        withUnsafeBytes(of: lo) { src in
            for idx in 0..<4 { bytes[idx] = src[idx] }
        }
        withUnsafeBytes(of: hi) { src in
            for idx in 0..<4 { bytes[4 + idx] = src[idx] }
        }
        return bytes
    }
}
