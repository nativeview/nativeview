import Foundation

/// Single validated OpenType variable-font axis coordinate (`tagBeU32`, `value`), matching
/// `nativeview_tables::font_variation::FontVariationAxis`.
public struct NvFontVariationAxis: Equatable, Hashable, Sendable {
    public let tagBeU32: UInt32
    public let value: Float

    public static let maxAxes: Int = 32

    public init?(tagBeU32: UInt32, value: Float) {
        guard Self.isValidTag(tagBeU32), value.isFinite else { return nil }
        self.tagBeU32 = tagBeU32
        self.value = value == 0 ? 0 : value
    }

    public init?(tag: String, value: Float) {
        guard let packed = Self.packTag(tag) else { return nil }
        self.init(tagBeU32: packed, value: value)
    }

    @inline(__always)
    public static func isValidTag(_ tag: UInt32) -> Bool {
        for shift in stride(from: 24, through: 0, by: -8) {
            let b = (tag >> shift) & 0xFF
            if b < 0x20 || b > 0x7E { return false }
        }
        return true
    }

    public static func packTag(_ tag: String) -> UInt32? {
        let utf8 = Array(tag.utf8)
        guard utf8.count == 4 else { return nil }
        var word: UInt32 = 0
        for b in utf8 {
            if b < 0x20 || b > 0x7E { return nil }
            word = (word << 8) | UInt32(b)
        }
        return word
    }

    /// Four-character printable ASCII OpenType axis tag (e.g. `"wght"`).
    public var tagString: String {
        let bytes: [UInt8] = [
            UInt8((tagBeU32 >> 24) & 0xFF),
            UInt8((tagBeU32 >> 16) & 0xFF),
            UInt8((tagBeU32 >> 8) & 0xFF),
            UInt8(tagBeU32 & 0xFF),
        ]
        return String(decoding: bytes, as: UTF8.self)
    }
}

/// Zero-copy validated view over an `nv.res.font_variations` payload (`[count, (tag_be_u32, value_bits)*]`),
/// bit-identical to `nativeview_tables::font_variation::FontVariations`.
public struct NvFontVariationsView: Equatable, Sendable {
    public static let resourceKind: Key64 = NvTables.Typography.fontVariationsResourceKind
    public static let maxAxes: Int = 32
    private static let negZeroBits: UInt32 = 0x8000_0000

    private let bytes: [UInt8]
    public let count: Int
    public var isEmpty: Bool { count == 0 }

    private init(bytes: [UInt8], count: Int) {
        self.bytes = bytes
        self.count = count
    }

    @inline(__always)
    private static func loadU32(_ bytes: [UInt8], at off: Int) -> UInt32 {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    /// Validates and wraps `bytes`, returning `nil` on malformed length, non-ASCII/unsorted/duplicate
    /// tags, `-0.0` bits, non-finite values, or `count > 32`.
    public static func decode(_ bytes: [UInt8]) -> NvFontVariationsView? {
        guard (bytes.count & 3) == 0, bytes.count >= 4 else { return nil }
        let countU32 = loadU32(bytes, at: 0)
        guard countU32 <= UInt32(maxAxes) else { return nil }
        let count = Int(countU32)
        guard bytes.count == (1 + count * 2) * 4 else { return nil }
        var prevTag: UInt32 = 0
        for i in 0..<count {
            let off = (1 + i * 2) * 4
            let tag = loadU32(bytes, at: off)
            guard NvFontVariationAxis.isValidTag(tag), (i == 0 || tag > prevTag) else { return nil }
            prevTag = tag
            let bits = loadU32(bytes, at: off + 4)
            guard bits != negZeroBits, Float(bitPattern: bits).isFinite else { return nil }
        }
        return NvFontVariationsView(bytes: bytes, count: count)
    }

    public func tagWord(at index: Int) -> UInt32 {
        precondition(index >= 0 && index < count)
        return Self.loadU32(bytes, at: (1 + index * 2) * 4)
    }

    public func value(at index: Int) -> Float {
        precondition(index >= 0 && index < count)
        return Float(bitPattern: Self.loadU32(bytes, at: (1 + index * 2) * 4 + 4))
    }

    public func axis(at index: Int) -> NvFontVariationAxis {
        NvFontVariationAxis(tagBeU32: tagWord(at: index), value: value(at: index))!
    }

    public var axes: [NvFontVariationAxis] {
        (0..<count).map { axis(at: $0) }
    }

    /// Formats this view as CSS `font-variation-settings` (`"normal"` when empty), escaping `\` and `"`.
    public func toCssString() -> String {
        guard count > 0 else { return "normal" }
        var out = ""
        for i in 0..<count {
            if i > 0 { out.append(", ") }
            let w = tagWord(at: i)
            out.append("\"")
            for shift in stride(from: 24, through: 0, by: -8) {
                let b = UInt8((w >> shift) & 0xFF)
                if b == 0x5C { out.append("\\\\") }
                else if b == 0x22 { out.append("\\\"") }
                else { out.append(Character(UnicodeScalar(b))) }
            }
            let v = value(at: i)
            let norm: Float = v == 0 ? 0 : v
            let numStr: String
            if norm.rounded(.towardZero) == norm, abs(norm) < 1e7 {
                numStr = String(Int(norm))
            } else {
                numStr = String(norm)
            }
            out.append("\" ")
            out.append(numStr)
        }
        return out
    }

    /// Encodes `axes` into a canonical `nv.res.font_variations` flat slab (deduplicated keeping last,
    /// `-0.0` canonicalized to `+0.0`, capped at 32, sorted strictly ascending by `tagBeU32`).
    public static func encode(_ axes: [NvFontVariationAxis]) -> [UInt8] {
        var list: [NvFontVariationAxis] = []
        list.reserveCapacity(min(axes.count, maxAxes))
        for raw in axes {
            guard NvFontVariationAxis.isValidTag(raw.tagBeU32), raw.value.isFinite else { continue }
            let val: Float = raw.value == 0 ? 0 : raw.value
            if let idx = list.firstIndex(where: { $0.tagBeU32 == raw.tagBeU32 }) {
                list[idx] = NvFontVariationAxis(tagBeU32: raw.tagBeU32, value: val)!
            } else if list.count < maxAxes {
                list.append(NvFontVariationAxis(tagBeU32: raw.tagBeU32, value: val)!)
            }
        }
        list.sort { $0.tagBeU32 < $1.tagBeU32 }
        var out: [UInt8] = []
        out.reserveCapacity((1 + list.count * 2) * 4)
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(UInt32(list.count))
        for a in list {
            putU32(a.tagBeU32)
            putU32(a.value.bitPattern)
        }
        return out
    }
}
