import Foundation
import NativeViewHost

/// Alias to the generated `NvShaderTables.Values.ShaderPreset` enum.
public typealias NvShaderPreset = NvShaderTables.Values.ShaderPreset

public extension NvShaderPreset {
    /// All 5 built-in presets in discriminant order (excluding `.custom`).
    static let builtins: [NvShaderPreset] = [
        .meshGradient,
        .auroraGlow,
        .rippleWave,
        .noiseGrain,
        .chromaticGlass,
    ]

    /// `true` when this preset evaluates a built-in portable shader program.
    var isBuiltin: Bool { self != .custom }
}

/// Bitflag wrapper over `NvShaderTables.Shader.shaderFlags` matching Rust `ShaderFlags`.
public struct NvShaderFlags: Hashable, Sendable {
    public static let animateBit: UInt32 = UInt32(NvShaderPolicy.shaderFlagAnimate)
    public static let clipToBoundsBit: UInt32 = UInt32(NvShaderPolicy.shaderFlagClipToBounds)
    public static let pausedBit: UInt32 = UInt32(NvShaderPolicy.shaderFlagPaused)
    public static let defaultRawValue: UInt32 = clipToBoundsBit

    public let rawValue: UInt32

    @inline(__always)
    public init(rawValue: UInt32 = defaultRawValue) {
        self.rawValue = rawValue
    }

    @inline(__always) public var animate: Bool { (rawValue & Self.animateBit) != 0 }
    @inline(__always) public var clipToBounds: Bool { (rawValue & Self.clipToBoundsBit) != 0 }
    @inline(__always) public var paused: Bool { (rawValue & Self.pausedBit) != 0 }
    @inline(__always) public var isRunning: Bool { animate && !paused }
}

/// Typed value carried by one shader uniform entry matching Rust `ShaderUniformValue`.
public enum NvShaderUniformValue: Equatable, Sendable {
    case float(Float)
    case vec2(SIMD2<Float>)
    case vec3(SIMD3<Float>)
    case vec4(SIMD4<Float>)
    case color(Rgba)
    case int(Int32)

    @inline(__always)
    public static func sanitizeFloat(_ v: Float) -> Float {
        (!v.isFinite || v == 0) ? 0 : v
    }

    @inline(__always)
    public static func colorToFloat4(_ c: Rgba) -> SIMD4<Float> {
        let inv: Float = 1.0 / 255.0
        return SIMD4<Float>(Float(c.r) * inv, Float(c.g) * inv, Float(c.b) * inv, Float(c.a) * inv)
    }

    @inline(__always)
    public var sanitized: NvShaderUniformValue {
        switch self {
        case let .float(v):
            return .float(Self.sanitizeFloat(v))
        case let .vec2(v):
            return .vec2(SIMD2<Float>(Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y)))
        case let .vec3(v):
            return .vec3(SIMD3<Float>(Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y), Self.sanitizeFloat(v.z)))
        case let .vec4(v):
            return .vec4(SIMD4<Float>(
                Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y),
                Self.sanitizeFloat(v.z), Self.sanitizeFloat(v.w)
            ))
        case .color, .int:
            return self
        }
    }

    @inline(__always)
    public var asFloat: Float? {
        if case let .float(v) = self { return v }
        return nil
    }

    @inline(__always)
    public var asVec2: SIMD2<Float>? {
        if case let .vec2(v) = self { return v }
        return nil
    }

    @inline(__always)
    public var asVec3: SIMD3<Float>? {
        if case let .vec3(v) = self { return v }
        return nil
    }

    @inline(__always)
    public var asVec4: SIMD4<Float>? {
        if case let .vec4(v) = self { return v }
        return nil
    }

    @inline(__always)
    public var asColor: Rgba? {
        if case let .color(c) = self { return c }
        return nil
    }

    @inline(__always)
    public var asRgbaFloat4: SIMD4<Float>? {
        switch self {
        case let .color(c): return Self.colorToFloat4(c)
        case let .vec4(v): return v
        default: return nil
        }
    }

    @inline(__always)
    public var asInt: Int32? {
        if case let .int(v) = self { return v }
        return nil
    }

    internal var tag: UInt32 {
        switch self {
        case .float: return NvShaderUniformsView.tagFloat
        case .vec2: return NvShaderUniformsView.tagVec2
        case .vec3: return NvShaderUniformsView.tagVec3
        case .vec4: return NvShaderUniformsView.tagVec4
        case .color: return NvShaderUniformsView.tagColor
        case .int: return NvShaderUniformsView.tagInt
        }
    }
}

/// Zero-copy validated view over a canonical `nv.res.shader_uniforms` flat resource buffer.
///
/// Mirrors Rust `ShaderUniforms::validate`:
/// - Header `[content_hash_lo, content_hash_hi, count]` with `count <= 32`.
/// - Every float lane is finite and never `-0.0` (`0x8000_0000`).
/// - Entry names are valid ASCII identifiers (`<= 64` bytes) with zeroed word padding, matching
///   `xxh64(name, 0)` and strictly ascending `(hash, name)` canonical order.
/// - Trailing content digest matches `xxh64_words(&words[2..], uniformsResourceKind)`.
public struct NvShaderUniformsView {
    public static let maxUniforms = NvShaderPolicy.maxShaderUniforms
    public static let maxNameBytes = NvShaderPolicy.maxUniformNameBytes

    internal static let tagFloat: UInt32 = 1
    internal static let tagVec2: UInt32 = 2
    internal static let tagVec3: UInt32 = 3
    internal static let tagVec4: UInt32 = 4
    internal static let tagColor: UInt32 = 5
    internal static let tagInt: UInt32 = 6
    private static let negZeroBits: UInt32 = Float(-0.0).bitPattern

    public let rawBytes: UnsafeRawBufferPointer
    public let contentHash: UInt64
    public let count: Int

    @inline(__always)
    private static func loadWord(_ raw: UnsafeRawBufferPointer, _ wordIndex: Int) -> UInt32 {
        UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: wordIndex &<< 2, as: UInt32.self))
    }

    @inline(__always)
    private static func isValidUniformName(_ bytes: UnsafeRawBufferPointer) -> Bool {
        let n = bytes.count
        guard n > 0, n <= maxNameBytes else { return false }
        let first = bytes[0]
        guard (first >= 0x41 && first <= 0x5A) || (first >= 0x61 && first <= 0x7A) || first == 0x5F else {
            return false
        }
        var i = 1
        while i < n {
            let b = bytes[i]
            let ok = (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) || (b >= 0x30 && b <= 0x39) || b == 0x5F
            if !ok { return false }
            i += 1
        }
        return true
    }

    @inline(__always)
    private static func isLexicographicallyLess(
        _ raw: UnsafeRawBufferPointer,
        _ lhsStart: Int, _ lhsLen: Int,
        _ rhsStart: Int, _ rhsLen: Int
    ) -> Bool {
        let minLen = min(lhsLen, rhsLen)
        var i = 0
        while i < minLen {
            let a = raw[lhsStart + i]
            let b = raw[rhsStart + i]
            if a != b { return a < b }
            i += 1
        }
        return lhsLen < rhsLen
    }

    @inline(__always)
    private static func valueWordCount(forTag tag: UInt32) -> Int? {
        switch tag {
        case tagFloat, tagColor, tagInt: return 1
        case tagVec2: return 2
        case tagVec3: return 3
        case tagVec4: return 4
        default: return nil
        }
    }

    /// Validates `bytes` with zero heap allocations and returns a borrowed view, or `nil` on any violation.
    public init?(bytes: UnsafeRawBufferPointer) {
        guard bytes.count >= 12, (bytes.count & 3) == 0 else { return nil }
        let wordCount = bytes.count >> 2
        let rawEntryCount = Self.loadWord(bytes, 2)
        guard rawEntryCount <= UInt32(Self.maxUniforms) else { return nil }
        let entryCount = Int(rawEntryCount)

        var pos = 3
        var hasPrev = false
        var prevHash: UInt64 = 0
        var prevNameStart = 0
        var prevNameLen = 0

        for _ in 0..<entryCount {
            guard pos + 3 <= wordCount else { return nil }
            let lo = Self.loadWord(bytes, pos)
            let hi = Self.loadWord(bytes, pos + 1)
            let tag = Self.loadWord(bytes, pos + 2)
            let hash = UInt64(lo) | (UInt64(hi) << 32)
            pos += 3

            guard let valWords = Self.valueWordCount(forTag: tag), pos + valWords <= wordCount else {
                return nil
            }
            if tag >= Self.tagFloat && tag <= Self.tagVec4 {
                for j in 0..<valWords {
                    let bits = Self.loadWord(bytes, pos + j)
                    if bits == Self.negZeroBits || !Float(bitPattern: bits).isFinite {
                        return nil
                    }
                }
            }
            pos += valWords

            guard pos < wordCount else { return nil }
            let rawNameLen = Self.loadWord(bytes, pos)
            guard rawNameLen > 0, rawNameLen <= UInt32(Self.maxNameBytes) else { return nil }
            let nameLen = Int(rawNameLen)
            let strWords = (nameLen + 3) >> 2
            guard pos + 1 + strWords <= wordCount else { return nil }

            let rem = nameLen & 3
            if rem != 0 {
                let padMask = ~((UInt32(1) << UInt32(rem * 8)) - 1)
                if (Self.loadWord(bytes, pos + strWords) & padMask) != 0 {
                    return nil
                }
            }

            let nameStart = (pos + 1) << 2
            let nameSlice = UnsafeRawBufferPointer(rebasing: bytes[nameStart..<(nameStart + nameLen)])
            guard Self.isValidUniformName(nameSlice) else { return nil }

            var nameHasher = Xxh64Hasher(seed: 0)
            nameHasher.update(nameSlice)
            guard nameHasher.digest() == hash else { return nil }

            if hasPrev {
                if hash < prevHash { return nil }
                if hash == prevHash && !Self.isLexicographicallyLess(bytes, prevNameStart, prevNameLen, nameStart, nameLen) {
                    return nil
                }
            }
            hasPrev = true
            prevHash = hash
            prevNameStart = nameStart
            prevNameLen = nameLen
            pos += 1 + strWords
        }

        guard pos == wordCount else { return nil }

        let storedHash = UInt64(Self.loadWord(bytes, 0)) | (UInt64(Self.loadWord(bytes, 1)) << 32)
        var contentHasher = Xxh64Hasher(seed: NvShaderTables.Shader.uniformsResourceKind.value)
        contentHasher.update(UnsafeRawBufferPointer(rebasing: bytes[8..<bytes.count]))
        guard contentHasher.digest() == storedHash else { return nil }

        self.rawBytes = bytes
        self.contentHash = storedHash
        self.count = entryCount
    }

    /// `true` when the buffer contains zero uniform entries.
    @inline(__always) public var isEmpty: Bool { count == 0 }

    /// Zero-allocation lookup by canonical `Key64` (`xxh64(name, 0)`).
    public func lookup(key: Key64) -> NvShaderUniformValue? {
        lookup(hash: key.value)
    }

    /// Zero-allocation lookup by precomputed `UInt64` XXH64 hash.
    public func lookup(hash target: UInt64) -> NvShaderUniformValue? {
        var pos = 3
        for _ in 0..<count {
            let lo = Self.loadWord(rawBytes, pos)
            let hi = Self.loadWord(rawBytes, pos + 1)
            let tag = Self.loadWord(rawBytes, pos + 2)
            let entryHash = UInt64(lo) | (UInt64(hi) << 32)
            pos += 3
            if entryHash > target { return nil }
            let valWords = Self.valueWordCount(forTag: tag) ?? 0
            if entryHash == target {
                return Self.decodeValue(rawBytes, tag: tag, wordOffset: pos)
            }
            pos += valWords
            let nameLen = Int(Self.loadWord(rawBytes, pos))
            pos += 1 + ((nameLen + 3) >> 2)
        }
        return nil
    }

    /// Zero-allocation hash-collision-safe lookup matching both `key` and exact UTF-8 `name`.
    public func lookup(key: Key64, name: String) -> NvShaderUniformValue? {
        let target = key.value
        var pos = 3
        for _ in 0..<count {
            let lo = Self.loadWord(rawBytes, pos)
            let hi = Self.loadWord(rawBytes, pos + 1)
            let tag = Self.loadWord(rawBytes, pos + 2)
            let entryHash = UInt64(lo) | (UInt64(hi) << 32)
            pos += 3
            if entryHash > target { return nil }
            let valWords = Self.valueWordCount(forTag: tag) ?? 0
            let valPos = pos
            pos += valWords
            let nameLen = Int(Self.loadWord(rawBytes, pos))
            let nameStart = (pos + 1) << 2
            pos += 1 + ((nameLen + 3) >> 2)
            if entryHash == target, name.utf8.count == nameLen {
                let slice = UnsafeRawBufferPointer(rebasing: rawBytes[nameStart..<(nameStart + nameLen)])
                if name.utf8.elementsEqual(slice) {
                    return Self.decodeValue(rawBytes, tag: tag, wordOffset: valPos)
                }
            }
        }
        return nil
    }

    /// Zero-allocation lookup by exact uniform name.
    public func lookup(name: String) -> NvShaderUniformValue? {
        lookup(key: Key64.of(name), name: name)
    }

    /// Iterates every `(hash, nameBytes, value)` entry with zero heap allocations.
    public func forEachEntry(_ body: (UInt64, UnsafeRawBufferPointer, NvShaderUniformValue) -> Void) {
        var pos = 3
        for _ in 0..<count {
            let lo = Self.loadWord(rawBytes, pos)
            let hi = Self.loadWord(rawBytes, pos + 1)
            let tag = Self.loadWord(rawBytes, pos + 2)
            let hash = UInt64(lo) | (UInt64(hi) << 32)
            pos += 3
            let valWords = Self.valueWordCount(forTag: tag) ?? 0
            let value = Self.decodeValue(rawBytes, tag: tag, wordOffset: pos)
            pos += valWords
            let nameLen = Int(Self.loadWord(rawBytes, pos))
            let nameStart = (pos + 1) << 2
            let nameSlice = UnsafeRawBufferPointer(rebasing: rawBytes[nameStart..<(nameStart + nameLen)])
            pos += 1 + ((nameLen + 3) >> 2)
            if let value {
                body(hash, nameSlice, value)
            }
        }
    }

    @inline(__always)
    public func float(for key: Key64, default fallback: Float) -> Float {
        lookup(key: key)?.asFloat ?? fallback
    }

    @inline(__always)
    public func vec2(for key: Key64, default fallback: SIMD2<Float>) -> SIMD2<Float> {
        lookup(key: key)?.asVec2 ?? fallback
    }

    @inline(__always)
    public func rgba(for key: Key64, default fallback: Rgba) -> SIMD4<Float> {
        lookup(key: key)?.asRgbaFloat4 ?? NvShaderUniformValue.colorToFloat4(fallback)
    }

    @inline(__always)
    private static func decodeValue(_ raw: UnsafeRawBufferPointer, tag: UInt32, wordOffset pos: Int) -> NvShaderUniformValue? {
        switch tag {
        case tagFloat:
            return .float(Float(bitPattern: loadWord(raw, pos)))
        case tagVec2:
            return .vec2(SIMD2<Float>(
                Float(bitPattern: loadWord(raw, pos)),
                Float(bitPattern: loadWord(raw, pos + 1))
            ))
        case tagVec3:
            return .vec3(SIMD3<Float>(
                Float(bitPattern: loadWord(raw, pos)),
                Float(bitPattern: loadWord(raw, pos + 1)),
                Float(bitPattern: loadWord(raw, pos + 2))
            ))
        case tagVec4:
            return .vec4(SIMD4<Float>(
                Float(bitPattern: loadWord(raw, pos)),
                Float(bitPattern: loadWord(raw, pos + 1)),
                Float(bitPattern: loadWord(raw, pos + 2)),
                Float(bitPattern: loadWord(raw, pos + 3))
            ))
        case tagColor:
            return .color(Rgba(packed: loadWord(raw, pos)))
        case tagInt:
            return .int(Int32(bitPattern: loadWord(raw, pos)))
        default:
            return nil
        }
    }

    /// Encodes a dictionary/list of `(name, value)` pairs into a canonical `nv.res.shader_uniforms`
    /// binary blob matching Rust `ShaderUniforms::write_words`.
    public static func encode(_ entries: [(String, NvShaderUniformValue)]) -> [UInt8]? {
        var canonical: [(hash: UInt64, name: String, value: NvShaderUniformValue)] = []
        canonical.reserveCapacity(entries.count)
        for (name, val) in entries {
            let utf8 = Array(name.utf8)
            let valid = utf8.withUnsafeBytes { isValidUniformName($0) }
            guard valid else { return nil }
            let hash = Xxh64.constId(name)
            let sanitized = val.sanitized
            if let existing = canonical.firstIndex(where: { $0.hash == hash && $0.name == name }) {
                canonical[existing].value = sanitized
            } else {
                canonical.append((hash, name, sanitized))
            }
        }
        guard canonical.count <= maxUniforms else { return nil }
        canonical.sort { lhs, rhs in
            if lhs.hash != rhs.hash { return lhs.hash < rhs.hash }
            return lhs.name.utf8.lexicographicallyPrecedes(rhs.name.utf8)
        }

        var words: [UInt32] = [0, 0, UInt32(canonical.count)]
        for entry in canonical {
            words.append(UInt32(truncatingIfNeeded: entry.hash))
            words.append(UInt32(truncatingIfNeeded: entry.hash >> 32))
            words.append(entry.value.tag)
            switch entry.value {
            case let .float(v):
                words.append(v.bitPattern)
            case let .vec2(v):
                words.append(v.x.bitPattern)
                words.append(v.y.bitPattern)
            case let .vec3(v):
                words.append(v.x.bitPattern)
                words.append(v.y.bitPattern)
                words.append(v.z.bitPattern)
            case let .vec4(v):
                words.append(v.x.bitPattern)
                words.append(v.y.bitPattern)
                words.append(v.z.bitPattern)
                words.append(v.w.bitPattern)
            case let .color(c):
                words.append(c.packed)
            case let .int(i):
                words.append(UInt32(bitPattern: i))
            }
            let utf8 = Array(entry.name.utf8)
            words.append(UInt32(utf8.count))
            var i = 0
            while i < utf8.count {
                let b0 = UInt32(utf8[i])
                let b1 = i + 1 < utf8.count ? UInt32(utf8[i + 1]) : 0
                let b2 = i + 2 < utf8.count ? UInt32(utf8[i + 2]) : 0
                let b3 = i + 3 < utf8.count ? UInt32(utf8[i + 3]) : 0
                words.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
                i += 4
            }
        }

        var bytes: [UInt8] = []
        bytes.reserveCapacity(words.count * 4)
        for w in words {
            withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) }
        }
        let digest: UInt64 = bytes.withUnsafeBytes { raw in
            var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.uniformsResourceKind.value)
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
