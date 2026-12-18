import Foundation
import NativeViewHost

/// Target shading language matching Rust `nativeview_shader::ShaderLanguage`.
public enum NvShaderLanguage: UInt8, Hashable, Sendable, CaseIterable {
    case sksl = 1
    case glslEs300 = 2
    case wgsl = 3
    case msl = 4
    case hlsl = 5
    case spirv = 6
}

/// Zero-copy validated view over a canonical `nv.res.shader_source` flat resource buffer.
///
/// Binary layout matching Rust `ShaderSource::write_words` / `ShaderSource::validate`:
/// `[content_hash_lo, content_hash_hi, mask, spirv_word_count, spirv_words...,
///   len_sksl, len_glsl, len_wgsl, len_msl, len_hlsl, utf8_padded...]`.
public struct NvShaderSourceView {
    public static let maxSourceBytes = NvShaderPolicy.maxShaderSourceBytes
    public static let maxSpirvBytes = NvShaderPolicy.maxShaderSpirvBytes
    public static let spirvMagic = UInt32(NvShaderPolicy.shaderSpirvMagic)
    public static let spirvMinWords = NvShaderPolicy.shaderSpirvMinWords
    /// Fixed header words (hash lo/hi, language mask, SPIR-V word count) before the SPIR-V words.
    static let headerWords = NvShaderPolicy.shaderSourceHeaderWords
    /// Text shading-language slots (SkSL, GLSL ES 3.00, WGSL, MSL, HLSL) in the string pack.
    static let textTargets = NvShaderPolicy.shaderSourceTextTargets

    public static let bitSksl: UInt32 = 1 << 0
    public static let bitGlslEs300: UInt32 = 1 << 1
    public static let bitWgsl: UInt32 = 1 << 2
    public static let bitMsl: UInt32 = 1 << 3
    public static let bitHlsl: UInt32 = 1 << 4
    public static let bitSpirv: UInt32 = 1 << 5
    private static let allLangMask: UInt32 = bitSksl | bitGlslEs300 | bitWgsl | bitMsl | bitHlsl | bitSpirv

    public let rawBytes: UnsafeRawBufferPointer
    public let contentHash: UInt64
    public let mask: UInt32
    public let spirvWordCount: Int

    private let spirvRange: Range<Int>
    private let ranges: (Range<Int>, Range<Int>, Range<Int>, Range<Int>, Range<Int>)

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

    /// Validates an aligned SPIR-V binary word stream matching Rust `validate_spirv_words`.
    public static func validateSpirvWords(_ words: [UInt32]) -> Bool {
        guard words.count >= spirvMinWords, words.count <= (maxSpirvBytes >> 2) else { return false }
        return words[0] == spirvMagic && words[3] != 0 && words[4] == 0
    }

    /// Validates a 4-byte-aligned little-endian SPIR-V binary buffer matching Rust `validate_spirv_bytes`.
    public static func validateSpirvBytes(_ bytes: UnsafeRawBufferPointer) -> Bool {
        guard (bytes.count & 3) == 0 else { return false }
        let wc = bytes.count >> 2
        guard wc >= spirvMinWords, wc <= (maxSpirvBytes >> 2) else { return false }
        return loadWord(bytes, 0) == spirvMagic && loadWord(bytes, 3) != 0 && loadWord(bytes, 4) == 0
    }

    /// Validates a single UTF-8 shader source byte slice matching Rust `validate_shader_text`.
    public static func validateShaderBytes(_ bytes: UnsafeRawBufferPointer, language: NvShaderLanguage) -> Bool {
        guard language != .spirv else { return false }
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
                case .hlsl:
                    if b == 0x6D /* 'm' */ {
                        hasEntry = matchesIdentToken(bytes, at: i, "main")
                    } else if b == 0x66 /* 'f' */ {
                        hasEntry = matchesIdentToken(bytes, at: i, "fs_main")
                    }
                case .spirv:
                    return false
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
        guard bytes.count >= (Self.headerWords + Self.textTargets) * 4, (bytes.count & 3) == 0 else { return nil }
        let wordCount = bytes.count >> 2
        let langMask = Self.loadWord(bytes, 2)
        guard langMask != 0, (langMask & ~Self.allLangMask) == 0 else { return nil }

        let maxSpirvWordsU32 = UInt32(Self.maxSpirvBytes >> 2)
        let spirvWcU32 = Self.loadWord(bytes, 3)
        if (langMask & Self.bitSpirv) != 0 {
            guard spirvWcU32 >= UInt32(Self.spirvMinWords), spirvWcU32 <= maxSpirvWordsU32 else { return nil }
        } else {
            guard spirvWcU32 == 0 else { return nil }
        }
        let spirvWc = Int(spirvWcU32)
        let packWordOffset = Self.headerWords + spirvWc
        guard wordCount >= packWordOffset + Self.textTargets else { return nil }

        let spirvRange = (Self.headerWords * 4)..<((Self.headerWords + spirvWc) * 4)
        if spirvWc > 0 {
            let spirvSlice = UnsafeRawBufferPointer(rebasing: bytes[spirvRange])
            guard Self.validateSpirvBytes(spirvSlice) else { return nil }
        }

        let maxSourceU32 = UInt32(Self.maxSourceBytes)
        let w0 = Self.loadWord(bytes, packWordOffset + 0)
        let w1 = Self.loadWord(bytes, packWordOffset + 1)
        let w2 = Self.loadWord(bytes, packWordOffset + 2)
        let w3 = Self.loadWord(bytes, packWordOffset + 3)
        let w4 = Self.loadWord(bytes, packWordOffset + 4)
        guard w0 <= maxSourceU32, w1 <= maxSourceU32, w2 <= maxSourceU32, w3 <= maxSourceU32, w4 <= maxSourceU32 else {
            return nil
        }
        let l0 = Int(w0)
        let l1 = Int(w1)
        let l2 = Int(w2)
        let l3 = Int(w3)
        let l4 = Int(w4)

        let totalBytes = l0 + l1 + l2 + l3 + l4
        let payloadWords = (totalBytes + 3) >> 2
        guard wordCount == packWordOffset + Self.textTargets + payloadWords else { return nil }

        let rem = totalBytes & 3
        if rem != 0 {
            let padMask = ~((UInt32(1) << UInt32(rem * 8)) - 1)
            if (Self.loadWord(bytes, wordCount - 1) & padMask) != 0 { return nil }
        }

        let base = (packWordOffset + Self.textTargets) * 4
        let r0 = base..<(base + l0)
        let r1 = r0.upperBound..<(r0.upperBound + l1)
        let r2 = r1.upperBound..<(r1.upperBound + l2)
        let r3 = r2.upperBound..<(r2.upperBound + l3)
        let r4 = r3.upperBound..<(r3.upperBound + l4)

        func validateSlot(_ bit: UInt32, _ lang: NvShaderLanguage, _ range: Range<Int>) -> Bool {
            let slice = UnsafeRawBufferPointer(rebasing: bytes[range])
            if (langMask & bit) != 0 {
                return Self.validateShaderBytes(slice, language: lang)
            }
            return slice.isEmpty
        }
        guard validateSlot(Self.bitSksl, .sksl, r0),
              validateSlot(Self.bitGlslEs300, .glslEs300, r1),
              validateSlot(Self.bitWgsl, .wgsl, r2),
              validateSlot(Self.bitMsl, .msl, r3),
              validateSlot(Self.bitHlsl, .hlsl, r4)
        else {
            return nil
        }

        let storedHash = UInt64(Self.loadWord(bytes, 0)) | (UInt64(Self.loadWord(bytes, 1)) << 32)
        var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.sourceResourceKind.value)
        hasher.update(UnsafeRawBufferPointer(rebasing: bytes[8..<bytes.count]))
        guard hasher.digest() == storedHash else { return nil }

        self.rawBytes = bytes
        self.contentHash = storedHash
        self.mask = langMask
        self.spirvWordCount = spirvWc
        self.spirvRange = spirvRange
        self.ranges = (r0, r1, r2, r3, r4)
    }

    private func decodeRange(_ bit: UInt32, _ range: Range<Int>) -> String? {
        guard (mask & bit) != 0 else { return nil }
        return String(decoding: UnsafeRawBufferPointer(rebasing: rawBytes[range]), as: UTF8.self)
    }

    public func has(_ language: NvShaderLanguage) -> Bool {
        let bit: UInt32 = switch language {
        case .sksl: Self.bitSksl
        case .glslEs300: Self.bitGlslEs300
        case .wgsl: Self.bitWgsl
        case .msl: Self.bitMsl
        case .hlsl: Self.bitHlsl
        case .spirv: Self.bitSpirv
        }
        return (mask & bit) != 0
    }

    public var sksl: String? { decodeRange(Self.bitSksl, ranges.0) }
    public var glslEs300: String? { decodeRange(Self.bitGlslEs300, ranges.1) }
    public var wgsl: String? { decodeRange(Self.bitWgsl, ranges.2) }
    public var msl: String? { decodeRange(Self.bitMsl, ranges.3) }
    public var hlsl: String? { decodeRange(Self.bitHlsl, ranges.4) }

    /// Zero-copy borrowed byte slice over the little-endian SPIR-V words, if attached.
    public var spirvBytes: UnsafeRawBufferPointer? {
        guard (mask & Self.bitSpirv) != 0 else { return nil }
        return UnsafeRawBufferPointer(rebasing: rawBytes[spirvRange])
    }

    /// Decoded SPIR-V `UInt32` words, if attached.
    public var spirvWords: [UInt32]? {
        guard (mask & Self.bitSpirv) != 0 else { return nil }
        var out: [UInt32] = []
        out.reserveCapacity(spirvWordCount)
        for idx in 0..<spirvWordCount {
            out.append(Self.loadWord(rawBytes, Self.headerWords + idx))
        }
        return out
    }

    public func source(for language: NvShaderLanguage) -> String? {
        switch language {
        case .sksl: return sksl
        case .glslEs300: return glslEs300
        case .wgsl: return wgsl
        case .msl: return msl
        case .hlsl: return hlsl
        case .spirv: return nil
        }
    }

    /// Encodes a multi-target shader source bundle matching Rust `ShaderSource::write_words`.
    public static func encode(
        sksl: String? = nil,
        glslEs300: String? = nil,
        wgsl: String? = nil,
        msl: String? = nil,
        hlsl: String? = nil,
        spirv: [UInt32]? = nil
    ) -> [UInt8]? {
        var mask: UInt32 = 0
        let spirvWordsToWrite: [UInt32]
        if let spirv {
            guard validateSpirvWords(spirv) else { return nil }
            mask |= bitSpirv
            spirvWordsToWrite = spirv
        } else {
            spirvWordsToWrite = []
        }

        let pairs: [(UInt32, NvShaderLanguage, String?)] = [
            (bitSksl, .sksl, sksl),
            (bitGlslEs300, .glslEs300, glslEs300),
            (bitWgsl, .wgsl, wgsl),
            (bitMsl, .msl, msl),
            (bitHlsl, .hlsl, hlsl),
        ]
        var utf8Parts: [[UInt8]] = []
        utf8Parts.reserveCapacity(Self.textTargets)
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

        var words: [UInt32] = []
        words.reserveCapacity(Self.headerWords + Self.textTargets + spirvWordsToWrite.count + (utf8Parts.reduce(0) { $0 + $1.count } + 3) / 4)
        words.append(0)
        words.append(0)
        words.append(mask)
        words.append(UInt32(spirvWordsToWrite.count))
        words.append(contentsOf: spirvWordsToWrite)
        words.append(UInt32(utf8Parts[0].count))
        words.append(UInt32(utf8Parts[1].count))
        words.append(UInt32(utf8Parts[2].count))
        words.append(UInt32(utf8Parts[3].count))
        words.append(UInt32(utf8Parts[4].count))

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
