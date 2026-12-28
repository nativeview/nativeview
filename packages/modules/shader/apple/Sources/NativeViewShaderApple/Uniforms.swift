import CNvAbi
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
        case let .float(v): return .float(Self.sanitizeFloat(v))
        case let .vec2(v): return .vec2(SIMD2<Float>(Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y)))
        case let .vec3(v): return .vec3(SIMD3<Float>(Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y), Self.sanitizeFloat(v.z)))
        case let .vec4(v): return .vec4(SIMD4<Float>(Self.sanitizeFloat(v.x), Self.sanitizeFloat(v.y), Self.sanitizeFloat(v.z), Self.sanitizeFloat(v.w)))
        case .color, .int: return self
        }
    }

    @inline(__always) public var asFloat: Float? { if case let .float(v) = self { return v }; return nil }
    @inline(__always) public var asVec2: SIMD2<Float>? { if case let .vec2(v) = self { return v }; return nil }
    @inline(__always) public var asVec3: SIMD3<Float>? { if case let .vec3(v) = self { return v }; return nil }
    @inline(__always) public var asVec4: SIMD4<Float>? { if case let .vec4(v) = self { return v }; return nil }
    @inline(__always) public var asColor: Rgba? { if case let .color(c) = self { return c }; return nil }
    @inline(__always) public var asInt: Int32? { if case let .int(v) = self { return v }; return nil }
    @inline(__always) public var asRgbaFloat4: SIMD4<Float>? {
        switch self {
        case let .color(c): return Self.colorToFloat4(c)
        case let .vec4(v): return v
        default: return nil
        }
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
        let isAlpha = { (b: UInt8) in (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) || b == 0x5F }
        guard isAlpha(bytes[0]) else { return false }
        for i in 1..<n where !(isAlpha(bytes[i]) || (bytes[i] >= 0x30 && bytes[i] <= 0x39)) { return false }
        return true
    }

    @inline(__always)
    private static func isLexicographicallyLess(
        _ raw: UnsafeRawBufferPointer, _ lhsStart: Int, _ lhsLen: Int, _ rhsStart: Int, _ rhsLen: Int
    ) -> Bool {
        for i in 0..<min(lhsLen, rhsLen) {
            let a = raw[lhsStart + i], b = raw[rhsStart + i]
            if a != b { return a < b }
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
            let hash = UInt64(Self.loadWord(bytes, pos)) | (UInt64(Self.loadWord(bytes, pos + 1)) << 32)
            let tag = Self.loadWord(bytes, pos + 2)
            pos += 3
            guard let valWords = Self.valueWordCount(forTag: tag), pos + valWords <= wordCount else { return nil }
            if tag >= Self.tagFloat && tag <= Self.tagVec4 {
                for j in 0..<valWords {
                    let bits = Self.loadWord(bytes, pos + j)
                    if bits == Self.negZeroBits || !Float(bitPattern: bits).isFinite { return nil }
                }
            }
            pos += valWords
            guard pos < wordCount else { return nil }
            let rawNameLen = Self.loadWord(bytes, pos)
            guard rawNameLen > 0, rawNameLen <= UInt32(Self.maxNameBytes) else { return nil }
            let nameLen = Int(rawNameLen), strWords = (nameLen + 3) >> 2
            guard pos + 1 + strWords <= wordCount else { return nil }
            let rem = nameLen & 3
            if rem != 0, (Self.loadWord(bytes, pos + strWords) & ~((UInt32(1) << UInt32(rem * 8)) - 1)) != 0 { return nil }
            let nameStart = (pos + 1) << 2
            let nameSlice = UnsafeRawBufferPointer(rebasing: bytes[nameStart..<(nameStart + nameLen)])
            guard Self.isValidUniformName(nameSlice) else { return nil }
            var nameHasher = Xxh64Hasher(seed: 0); nameHasher.update(nameSlice)
            guard nameHasher.digest() == hash else { return nil }
            if hasPrev && (hash < prevHash || (hash == prevHash && !Self.isLexicographicallyLess(bytes, prevNameStart, prevNameLen, nameStart, nameLen))) { return nil }
            hasPrev = true; prevHash = hash; prevNameStart = nameStart; prevNameLen = nameLen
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
    public func lookup(key: Key64) -> NvShaderUniformValue? { lookup(hash: key.value) }

    @inline(__always)
    private func scanEntries(_ body: (UInt64, UInt32, Int, UnsafeRawBufferPointer) -> Bool) {
        var pos = 3
        for _ in 0..<count {
            let entryHash = UInt64(Self.loadWord(rawBytes, pos)) | (UInt64(Self.loadWord(rawBytes, pos + 1)) << 32)
            let tag = Self.loadWord(rawBytes, pos + 2)
            let valPos = pos + 3
            pos = valPos + (Self.valueWordCount(forTag: tag) ?? 0)
            let nameLen = Int(Self.loadWord(rawBytes, pos))
            let nameStart = (pos + 1) << 2
            pos += 1 + ((nameLen + 3) >> 2)
            let slice = UnsafeRawBufferPointer(rebasing: rawBytes[nameStart..<(nameStart + nameLen)])
            if !body(entryHash, tag, valPos, slice) { return }
        }
    }

    /// Zero-allocation lookup by precomputed `UInt64` XXH64 hash.
    public func lookup(hash target: UInt64) -> NvShaderUniformValue? {
        var found: NvShaderUniformValue?
        scanEntries { entryHash, tag, valPos, _ in
            if entryHash >= target {
                if entryHash == target { found = Self.decodeValue(rawBytes, tag: tag, wordOffset: valPos) }
                return false
            }
            return true
        }
        return found
    }

    /// Zero-allocation hash-collision-safe lookup matching both `key` and exact UTF-8 `name`.
    public func lookup(key: Key64, name: String) -> NvShaderUniformValue? {
        let target = key.value
        var found: NvShaderUniformValue?
        scanEntries { entryHash, tag, valPos, slice in
            if entryHash > target { return false }
            if entryHash == target, name.utf8.count == slice.count, name.utf8.elementsEqual(slice) {
                found = Self.decodeValue(rawBytes, tag: tag, wordOffset: valPos)
                return false
            }
            return true
        }
        return found
    }

    /// Zero-allocation lookup by exact uniform name.
    public func lookup(name: String) -> NvShaderUniformValue? { lookup(key: Key64.of(name), name: name) }

    /// Iterates every `(hash, nameBytes, value)` entry with zero heap allocations.
    public func forEachEntry(_ body: (UInt64, UnsafeRawBufferPointer, NvShaderUniformValue) -> Void) {
        scanEntries { hash, tag, valPos, slice in
            if let value = Self.decodeValue(rawBytes, tag: tag, wordOffset: valPos) { body(hash, slice, value) }
            return true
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
        @inline(__always) func f(_ i: Int) -> Float { Float(bitPattern: loadWord(raw, pos + i)) }
        switch tag {
        case tagFloat: return .float(f(0))
        case tagVec2: return .vec2(SIMD2<Float>(f(0), f(1)))
        case tagVec3: return .vec3(SIMD3<Float>(f(0), f(1), f(2)))
        case tagVec4: return .vec4(SIMD4<Float>(f(0), f(1), f(2), f(3)))
        case tagColor: return .color(Rgba(packed: loadWord(raw, pos)))
        case tagInt: return .int(Int32(bitPattern: loadWord(raw, pos)))
        default: return nil
        }
    }

    /// Encodes a dictionary/list of `(name, value)` pairs into a canonical `nv.res.shader_uniforms`
    /// binary blob matching Rust `ShaderUniforms::write_words`.
    public static func encode(_ entries: [(String, NvShaderUniformValue)]) -> [UInt8]? {
        var canonical: [(hash: UInt64, name: String, value: NvShaderUniformValue)] = []
        canonical.reserveCapacity(entries.count)
        for (name, val) in entries {
            let utf8 = Array(name.utf8)
            guard utf8.withUnsafeBytes({ isValidUniformName($0) }) else { return nil }
            let hash = Xxh64.constId(name), sanitized = val.sanitized
            if let existing = canonical.firstIndex(where: { $0.hash == hash && $0.name == name }) {
                canonical[existing].value = sanitized
            } else { canonical.append((hash, name, sanitized)) }
        }
        guard canonical.count <= maxUniforms else { return nil }
        canonical.sort { $0.hash != $1.hash ? $0.hash < $1.hash : $0.name.utf8.lexicographicallyPrecedes($1.name.utf8) }

        var words: [UInt32] = [0, 0, UInt32(canonical.count)]
        for entry in canonical {
            words.append(contentsOf: [UInt32(truncatingIfNeeded: entry.hash), UInt32(truncatingIfNeeded: entry.hash >> 32), entry.value.tag])
            switch entry.value {
            case let .float(v): words.append(v.bitPattern)
            case let .vec2(v): words.append(contentsOf: [v.x.bitPattern, v.y.bitPattern])
            case let .vec3(v): words.append(contentsOf: [v.x.bitPattern, v.y.bitPattern, v.z.bitPattern])
            case let .vec4(v): words.append(contentsOf: [v.x.bitPattern, v.y.bitPattern, v.z.bitPattern, v.w.bitPattern])
            case let .color(c): words.append(c.packed)
            case let .int(i): words.append(UInt32(bitPattern: i))
            }
            let utf8 = Array(entry.name.utf8)
            words.append(UInt32(utf8.count))
            for i in stride(from: 0, to: utf8.count, by: 4) {
                let b = { (k: Int) -> UInt32 in i + k < utf8.count ? UInt32(utf8[i + k]) << UInt32(k * 8) : 0 }
                words.append(b(0) | b(1) | b(2) | b(3))
            }
        }
        var bytes: [UInt8] = []
        bytes.reserveCapacity(words.count * 4)
        for w in words { withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) } }
        let digest: UInt64 = bytes.withUnsafeBytes { raw in
            var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.uniformsResourceKind.value)
            hasher.update(UnsafeRawBufferPointer(rebasing: raw[8..<raw.count]))
            return hasher.digest()
        }
        withUnsafeBytes(of: digest.littleEndian) { for idx in 0..<8 { bytes[idx] = $0[idx] } }
        return bytes
    }
}

/// Zero-copy borrowed view over one node's sorted `NvParamOverride` slice for shader uniforms.
public struct NvShaderParamOverrides {
    public static var empty: NvShaderParamOverrides { NvShaderParamOverrides(UnsafeBufferPointer(start: nil, count: 0)) }
    private let buffer: UnsafeBufferPointer<NvParamOverride>

    public init(_ buffer: UnsafeBufferPointer<NvParamOverride>) { self.buffer = buffer }
    @inline(__always) public var isEmpty: Bool { buffer.isEmpty }
    @inline(__always) public var count: Int { buffer.count }

    /// O(log N) binary-search lookup by `Key64` (`key` is sorted strictly ascending per node).
    public func lookup(key: Key64) -> NvShaderUniformValue? {
        var lo = 0, hi = buffer.count
        while lo < hi {
            let mid = (lo + hi) >> 1, k = buffer[mid].key
            if k < key.value { lo = mid + 1 }
            else if k > key.value { hi = mid }
            else { return Self.decode(buffer[mid]) }
        }
        return nil
    }

    /// Deterministic XXH64 hash over `(key, kind, raw value bits)` (`0` when empty).
    public var contentHash: UInt64 {
        guard !buffer.isEmpty else { return 0 }
        var h = Xxh64Hasher(seed: NvShaderTables.Shader.uniformsResourceKind.value ^ 0x5041_5241_4D4F_5652)
        for o in buffer {
            h.update(u64: o.key); h.update(u32: o.kind)
            h.update(u32: o.values.0.bitPattern); h.update(u32: o.values.1.bitPattern)
            h.update(u32: o.values.2.bitPattern); h.update(u32: o.values.3.bitPattern)
        }
        let d = h.digest()
        return d == 0 ? 1 : d
    }

    /// Mixes authored `base` hash with `overrides` hash (`base` unchanged when `overrides == 0`).
    public static func combineHash(base: UInt64, overrides: UInt64) -> UInt64 {
        guard overrides != 0 else { return base }
        var h = Xxh64Hasher(seed: base)
        h.update(u64: overrides)
        return h.digest()
    }

    private static func decode(_ o: NvParamOverride) -> NvShaderUniformValue? {
        let v = o.values, s = NvShaderUniformValue.sanitizeFloat
        switch o.kind {
        case nvParamOverrideF32: return .float(s(v.0))
        case nvParamOverrideVec2: return .vec2(SIMD2(s(v.0), s(v.1)))
        case nvParamOverrideVec3: return .vec3(SIMD3(s(v.0), s(v.1), s(v.2)))
        case nvParamOverrideVec4: return .vec4(SIMD4(s(v.0), s(v.1), s(v.2), s(v.3)))
        case nvParamOverrideColorRgba:
            let c = { (x: Float) -> Float in min(max(s(x), 0), 1) }
            return .vec4(SIMD4(c(v.0), c(v.1), c(v.2), c(v.3)))
        case nvParamOverrideI32: return .int(Int32(bitPattern: v.0.bitPattern))
        default: return nil
        }
    }
}
