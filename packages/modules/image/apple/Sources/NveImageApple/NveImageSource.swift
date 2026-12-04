import Foundation
import NveHost

/// Convenience alias for `NveImageTables.Image` (`NveImageTables.generated.swift`).
public typealias NveImageTable = NveImageTables.Image

/// Canonical `nve.res.image_src` flat resource (`[tag: u32 LE, byte_len: u32 LE, payload zero-padded to 4 B]`).
public enum NveImageSource: Equatable, Sendable {
    case url(String)
    case encoded([UInt8])

    /// Canonical `FlatResource::KIND` key (`nve.res.image_src`).
    public static let kind: Key64 = NveImageTables.Image.srcResourceKind
    /// Maximum UTF-8 byte length of a `Url` payload (single-sourced from `IMAGE_CACHE_POLICY`).
    public static let maxSourceStringBytes = NveImageCachePolicy.maxImageUrlBytes
    /// Maximum byte length of an `EncodedBytes` payload (32 MiB).
    public static let maxEncodedBytes = 32 * 1024 * 1024

    public init?(resourceBytes b: [UInt8]) {
        guard let decoded = b.withUnsafeBytes({ NveImageSource(resourceBytes: $0) }) else {
            return nil
        }
        self = decoded
    }

    public init?(resourceBytes raw: UnsafeRawBufferPointer) {
        guard raw.count >= 8, (raw.count & 3) == 0 else { return nil }
        let tag = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 0, as: UInt32.self))
        let len = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 4, as: UInt32.self))
        let maxLen: Int
        switch tag {
        case 0: maxLen = Self.maxSourceStringBytes
        case 1: maxLen = Self.maxEncodedBytes
        default: return nil
        }
        let lenInt = Int(len)
        guard lenInt <= maxLen else { return nil }
        let padded = (lenInt + 3) & ~3
        guard raw.count == 8 + padded else { return nil }
        for i in (8 + lenInt)..<raw.count where raw[i] != 0 { return nil }
        let slice = UnsafeRawBufferPointer(rebasing: raw[8..<(8 + lenInt)])
        if tag == 0 {
            guard Utf8.isValid(slice) else { return nil }
            self = .url(String(decoding: slice, as: UTF8.self))
        } else {
            self = .encoded(Array(slice))
        }
    }

    /// Stable decoded-image cache key matching C++ `nve::image::image_cache_key`: the URL itself,
    /// or `bytes:<16-hex>:<len>` for inline encoded bytes.
    public var cacheKey: String {
        switch self {
        case let .url(url): return url
        case let .encoded(bytes): return Self.encodedCacheKey(bytes)
        }
    }

    public static func encodedCacheKey(_ bytes: [UInt8]) -> String {
        let hex = String(Xxh64.hash(bytes), radix: 16, uppercase: false)
        let padded = hex.count < 16 ? String(repeating: "0", count: 16 - hex.count) + hex : hex
        return "bytes:\(padded):\(bytes.count)"
    }

    /// Encodes this source into canonical `nve.res.image_src` wire bytes
    /// (`[tag: u32 LE, byte_len: u32 LE, payload zero-padded to 4 B]`).
    public func encode() -> [UInt8] {
        let tag: UInt32
        let payload: [UInt8]
        switch self {
        case let .url(url):
            tag = 0
            payload = Array(url.utf8)
        case let .encoded(bytes):
            tag = 1
            payload = bytes
        }
        let pad = (4 - (payload.count & 3)) & 3
        var out = [UInt8](repeating: 0, count: 8 + payload.count + pad)
        var tagLE = tag.littleEndian
        var lenLE = UInt32(payload.count).littleEndian
        withUnsafeBytes(of: &tagLE) { for i in 0..<4 { out[i] = $0[i] } }
        withUnsafeBytes(of: &lenLE) { for i in 0..<4 { out[4 + i] = $0[i] } }
        out.replaceSubrange(8..<(8 + payload.count), with: payload)
        return out
    }

    /// Decodes a non-`data:` URL directly from a borrowed `nve.res.image_src` slice (rejecting inline
    /// raster bytes and `data:` URIs, for memory-constrained WidgetKit extensions).
    public static func decodeNonDataUrl(_ raw: UnsafeRawBufferPointer) -> String? {
        guard case let .url(url) = NveImageSource(resourceBytes: raw),
              url.prefix(5).lowercased() != "data:"
        else { return nil }
        return url
    }
}
