/// Zero-copy decoder and canonical encoder for flat UTF-8 text resources (`nv.res.text`,
/// `nativeview_store::TextRes`), word-identical to Rust:
/// `[byte_len: u32, zero_padded_utf8_words...]`.
public enum NvTextRes {
    public static let kind: Key64 = NvTables.Typography.listMarkerResourceKind
    public static let maxBytes: Int = Int(nvResTextMaxBytes)

    @inline(__always)
    private static func loadU32(_ bytes: UnsafeRawBufferPointer, at off: Int) -> UInt32 {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    /// Validates an `nv.res.text` payload and returns a zero-copy borrowed UTF-8 byte slice
    /// (`bytes[4 ..< 4 + byteLen]`), or `nil` on malformed alignment, lying length, non-zero pad
    /// bytes, oversized length, or invalid UTF-8.
    public static func decodeBytes(_ bytes: UnsafeRawBufferPointer) -> UnsafeRawBufferPointer? {
        guard (bytes.count & 3) == 0, bytes.count >= 4 else { return nil }
        let lenU32 = loadU32(bytes, at: 0)
        guard lenU32 <= nvResTextMaxBytes else { return nil }
        let len = Int(lenU32)
        let padded = (len + 3) & ~3
        guard bytes.count == 4 + padded else { return nil }
        var i = 4 + len
        while i < bytes.count {
            if bytes[i] != 0 { return nil }
            i += 1
        }
        if len == 0 {
            return UnsafeRawBufferPointer(start: nil, count: 0)
        }
        let slice = UnsafeRawBufferPointer(rebasing: bytes[4 ..< 4 + len])
        guard Utf8.isValid(slice) else { return nil }
        return slice
    }

    /// Validates and decodes a borrowed `nv.res.text` buffer into a `String`, or `nil` if invalid.
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> String? {
        guard let slice = decodeBytes(bytes) else { return nil }
        if slice.isEmpty { return "" }
        return String(decoding: slice, as: UTF8.self)
    }

    /// Validates and decodes an `nv.res.text` byte array into a `String`, or `nil` if invalid.
    public static func decode(_ bytes: [UInt8]) -> String? {
        bytes.withUnsafeBytes { decode($0) }
    }

    /// Encodes `text` into canonical `nv.res.text` bytes (`nil` if UTF-8 length exceeds `maxBytes`).
    public static func encode(_ text: String) -> [UInt8]? {
        var copy = text
        return copy.withUTF8 { utf8 in
            guard utf8.count <= maxBytes else { return nil }
            let padded = (utf8.count + 3) & ~3
            var out = [UInt8](repeating: 0, count: 4 + padded)
            let n = UInt32(utf8.count)
            out[0] = UInt8(n & 0xFF)
            out[1] = UInt8((n >> 8) & 0xFF)
            out[2] = UInt8((n >> 16) & 0xFF)
            out[3] = UInt8((n >> 24) & 0xFF)
            if !utf8.isEmpty {
                out.withUnsafeMutableBytes { dst in
                    dst.baseAddress!.advanced(by: 4).copyMemory(from: utf8.baseAddress!, byteCount: utf8.count)
                }
            }
            return out
        }
    }
}
