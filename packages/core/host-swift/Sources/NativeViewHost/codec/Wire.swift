/// Positional little-endian binary codec (`WireWriter` / `WireReader`) bit-identical to Rust
/// `nativeview-codec` (`ByteWriter` / `ByteReader`).

public enum WireCodecError: Error, Equatable, Sendable {
    case truncated
    case trailingBytes(Int)
    case badBool(UInt8)
    case invalidUtf8
    case invalidEnum(String, Int64)
    case lenOverflow
    case depthExceeded
    case invalidHandle(String)
}

/// Hard DoS caps matching Rust `nativeview-codec` (`DEFAULT_MAX_BYTES`, `DEFAULT_MAX_ITEMS`, `DEFAULT_MAX_DEPTH`).
public let wireDefaultMaxBytes: Int = 16 * 1024 * 1024
public let wireDefaultMaxItems: UInt32 = 65_536
public let wireDefaultMaxDepth: UInt32 = 64

@inline(__always)
public func canonicalF32Bits(_ v: Float) -> UInt32 {
    if v.isNaN { return 0x7FC0_0000 }
    if v == 0.0 { return 0 }
    return v.bitPattern
}

@inline(__always)
public func canonicalF64Bits(_ v: Double) -> UInt64 {
    if v.isNaN { return 0x7FF8_0000_0000_0000 }
    if v == 0.0 { return 0 }
    return v.bitPattern
}

public struct WireWriter: Sendable {
    public private(set) var bytes: [UInt8]

    public init(capacity: Int = 64) {
        bytes = []
        bytes.reserveCapacity(capacity)
    }

    public mutating func clear() {
        bytes.removeAll(keepingCapacity: true)
    }

    public mutating func putRaw(_ slice: [UInt8]) {
        bytes.append(contentsOf: slice)
    }

    public mutating func putU8(_ v: UInt8) {
        bytes.append(v)
    }

    public mutating func putBool(_ v: Bool) {
        bytes.append(v ? 1 : 0)
    }

    public mutating func putU16(_ v: UInt16) {
        bytes.append(UInt8(truncatingIfNeeded: v))
        bytes.append(UInt8(truncatingIfNeeded: v >> 8))
    }

    public mutating func putU32(_ v: UInt32) {
        bytes.append(UInt8(truncatingIfNeeded: v))
        bytes.append(UInt8(truncatingIfNeeded: v >> 8))
        bytes.append(UInt8(truncatingIfNeeded: v >> 16))
        bytes.append(UInt8(truncatingIfNeeded: v >> 24))
    }

    public mutating func putI32(_ v: Int32) {
        putU32(UInt32(bitPattern: v))
    }

    public mutating func putU64(_ v: UInt64) {
        putU32(UInt32(truncatingIfNeeded: v))
        putU32(UInt32(truncatingIfNeeded: v >> 32))
    }

    public mutating func putI64(_ v: Int64) {
        putU64(UInt64(bitPattern: v))
    }

    public mutating func putF32(_ v: Float) {
        putU32(canonicalF32Bits(v))
    }

    public mutating func putF64(_ v: Double) {
        putU64(canonicalF64Bits(v))
    }

    public mutating func patchU32(at offset: Int, _ v: UInt32) throws(WireCodecError) {
        guard offset >= 0, offset <= bytes.count, bytes.count - offset >= 4 else {
            throw .lenOverflow
        }
        bytes[offset] = UInt8(truncatingIfNeeded: v)
        bytes[offset + 1] = UInt8(truncatingIfNeeded: v >> 8)
        bytes[offset + 2] = UInt8(truncatingIfNeeded: v >> 16)
        bytes[offset + 3] = UInt8(truncatingIfNeeded: v >> 24)
    }

    public mutating func putLen(_ n: Int) throws(WireCodecError) {
        guard n >= 0, let raw = UInt32(exactly: n) else { throw .lenOverflow }
        putU32(raw)
    }

    public mutating func putBytes(_ data: [UInt8]) throws(WireCodecError) {
        guard data.count <= wireDefaultMaxBytes else { throw .lenOverflow }
        try putLen(data.count)
        bytes.append(contentsOf: data)
    }

    public mutating func putStr(_ s: String) throws(WireCodecError) {
        var text = s
        try text.withUTF8 { (utf8) throws(WireCodecError) in
            guard utf8.count <= wireDefaultMaxBytes else { throw .lenOverflow }
            try putLen(utf8.count)
            bytes.append(contentsOf: utf8)
        }
    }
}

public struct WireReader: Sendable {
    private let data: ArraySlice<UInt8>
    public private(set) var position: Int = 0
    private var depth: UInt32 = 0

    public init(_ data: [UInt8]) {
        self.data = ArraySlice(data)
    }

    public init(_ data: ArraySlice<UInt8>) {
        self.data = data
    }

    public var remaining: Int { data.count - position }

    public mutating func enterDepth() throws(WireCodecError) {
        guard depth < wireDefaultMaxDepth else { throw .depthExceeded }
        depth += 1
    }

    public mutating func leaveDepth() {
        if depth > 0 {
            depth -= 1
        }
    }

    public func requireEnd() throws(WireCodecError) {
        if remaining != 0 { throw .trailingBytes(remaining) }
    }

    public mutating func readExact(_ count: Int) throws(WireCodecError) -> ArraySlice<UInt8> {
        guard count >= 0, count <= remaining else { throw .truncated }
        let start = data.startIndex + position
        let slice = data[start..<(start + count)]
        position += count
        return slice
    }

    public mutating func readU8() throws(WireCodecError) -> UInt8 {
        guard position < data.count else { throw .truncated }
        let b = data[data.startIndex + position]
        position += 1
        return b
    }

    public mutating func readBool() throws(WireCodecError) -> Bool {
        let b = try readU8()
        switch b {
        case 0: return false
        case 1: return true
        default: throw .badBool(b)
        }
    }

    public mutating func readU16() throws(WireCodecError) -> UInt16 {
        let s = try readExact(2)
        let i = s.startIndex
        return UInt16(s[i]) | (UInt16(s[i + 1]) << 8)
    }

    public mutating func readU32() throws(WireCodecError) -> UInt32 {
        let s = try readExact(4)
        let i = s.startIndex
        return UInt32(s[i])
            | (UInt32(s[i + 1]) << 8)
            | (UInt32(s[i + 2]) << 16)
            | (UInt32(s[i + 3]) << 24)
    }

    public mutating func readI32() throws(WireCodecError) -> Int32 {
        Int32(bitPattern: try readU32())
    }

    public mutating func readU64() throws(WireCodecError) -> UInt64 {
        let lo = UInt64(try readU32())
        let hi = UInt64(try readU32())
        return lo | (hi << 32)
    }

    public mutating func readI64() throws(WireCodecError) -> Int64 {
        Int64(bitPattern: try readU64())
    }

    public mutating func readF32() throws(WireCodecError) -> Float {
        let raw = Float(bitPattern: try readU32())
        return Float(bitPattern: canonicalF32Bits(raw))
    }

    public mutating func readF64() throws(WireCodecError) -> Double {
        let raw = Double(bitPattern: try readU64())
        return Double(bitPattern: canonicalF64Bits(raw))
    }

    public mutating func readBytes() throws(WireCodecError) -> [UInt8] {
        let rawLen = try readU32()
        guard rawLen <= UInt32(wireDefaultMaxBytes) else { throw .lenOverflow }
        guard UInt64(rawLen) <= UInt64(remaining) else { throw .truncated }
        return Array(try readExact(Int(rawLen)))
    }

    public mutating func readStr() throws(WireCodecError) -> String {
        let rawLen = try readU32()
        guard rawLen <= UInt32(wireDefaultMaxBytes) else { throw .lenOverflow }
        guard UInt64(rawLen) <= UInt64(remaining) else { throw .truncated }
        let slice = try readExact(Int(rawLen))
        guard Utf8.isValid(slice) else {
            throw .invalidUtf8
        }
        return String(decoding: slice, as: UTF8.self)
    }
}

/// Decodes a raw UTF-8 byte array, throwing `WireCodecError.invalidUtf8` on invalid bytes.
public func nvDecodeRawStr(_ bytes: [UInt8]) throws(WireCodecError) -> String {
    guard Utf8.isValid(bytes[...]) else { throw .invalidUtf8 }
    return String(decoding: bytes, as: UTF8.self)
}

/// Decodes an `OptRawStr` payload (`[0]` -> `nil`, `[1, utf8...]` -> `String`).
public func nvDecodeOptRawStr(_ bytes: [UInt8]) throws(WireCodecError) -> String? {
    guard let tag = bytes.first else { throw .truncated }
    if tag == 0 {
        guard bytes.count == 1 else { throw .trailingBytes(bytes.count - 1) }
        return nil
    }
    guard tag == 1 else { throw .badBool(tag) }
    let tail = bytes.dropFirst()
    guard Utf8.isValid(tail) else { throw .invalidUtf8 }
    return String(decoding: tail, as: UTF8.self)
}

/// Decodes an `OptRawBytes` payload (`[0]` -> `nil`, `[1, bytes...]` -> `[UInt8]`).
public func nvDecodeOptRawBytes(_ bytes: [UInt8]) throws(WireCodecError) -> [UInt8]? {
    guard let tag = bytes.first else { throw .truncated }
    if tag == 0 {
        guard bytes.count == 1 else { throw .trailingBytes(bytes.count - 1) }
        return nil
    }
    guard tag == 1 else { throw .badBool(tag) }
    return Array(bytes.dropFirst())
}

/// Encodes an `OptRawStr` payload (`[0]` or `[1, utf8...]`).
public func nvEncodeOptRawStr(_ value: String?) -> [UInt8] {
    guard let value else { return [0] }
    var out: [UInt8] = [1]
    out.append(contentsOf: value.utf8)
    return out
}

/// Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`).
public func nvEncodeOptRawBytes(_ value: [UInt8]?) -> [UInt8] {
    guard let value else { return [0] }
    var out: [UInt8] = [1]
    out.append(contentsOf: value)
    return out
}
