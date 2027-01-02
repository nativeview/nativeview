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

    @usableFromInline
    mutating func _putRawWireBytes(_ raw: UnsafeRawBufferPointer) throws(WireCodecError) {
        guard raw.count <= wireDefaultMaxBytes else { throw .lenOverflow }
        try putLen(raw.count)
        if !raw.isEmpty {
            bytes.append(contentsOf: raw)
        }
    }

    @inlinable
    public mutating func putBytes<B: WireBytes>(_ data: B) throws(WireCodecError) {
        let err = data.withWireBytes { raw -> WireCodecError? in
            do throws(WireCodecError) {
                try _putRawWireBytes(raw)
                return nil
            } catch {
                return error
            }
        }
        if let err { throw err }
    }

    public mutating func putStr(_ s: String) throws(WireCodecError) {
        var text = s
        let err: WireCodecError? = text.withUTF8 { utf8 in
            do throws(WireCodecError) {
                guard utf8.count <= wireDefaultMaxBytes else { throw .lenOverflow }
                try putLen(utf8.count)
                bytes.append(contentsOf: utf8)
                return nil
            } catch {
                return error
            }
        }
        if let err { throw err }
    }
}

public struct WireReader: @unchecked Sendable {
    private enum Storage {
        case array(ArraySlice<UInt8>)
        case unsafe(UnsafeBufferPointer<UInt8>)
    }

    private let storage: Storage
    public private(set) var position: Int = 0
    private var depth: UInt32 = 0

    public init(_ data: [UInt8]) {
        self.storage = .array(ArraySlice(data))
    }

    public init(_ data: ArraySlice<UInt8>) {
        self.storage = .array(data)
    }

    /// Borrows a contiguous native byte buffer without copying into `[UInt8]`.
    public init(unsafeBuffer: UnsafeBufferPointer<UInt8>) {
        self.storage = .unsafe(unsafeBuffer)
    }

    /// Borrows a raw native byte buffer without copying into `[UInt8]`.
    public init(unsafeRawBuffer: UnsafeRawBufferPointer) {
        let typed = UnsafeBufferPointer<UInt8>(
            start: unsafeRawBuffer.baseAddress?.assumingMemoryBound(to: UInt8.self),
            count: unsafeRawBuffer.count
        )
        self.storage = .unsafe(typed)
    }

    public var count: Int {
        switch storage {
        case .array(let s): return s.count
        case .unsafe(let b): return b.count
        }
    }

    public var remaining: Int { count - position }

    public mutating func enterDepth() throws(WireCodecError) {
        guard depth < wireDefaultMaxDepth else { throw .depthExceeded }
        depth += 1
    }

    public mutating func leaveDepth() {
        if depth > 0 { depth -= 1 }
    }

    public func requireEnd() throws(WireCodecError) {
        if remaining != 0 { throw .trailingBytes(remaining) }
    }

    @inline(__always)
    private func byteAt(_ offset: Int) -> UInt8 {
        switch storage {
        case .array(let s): return s[s.startIndex + offset]
        case .unsafe(let b): return b[offset]
        }
    }

    public mutating func readExact(_ count: Int) throws(WireCodecError) -> ArraySlice<UInt8> {
        guard count >= 0, count <= remaining else { throw .truncated }
        let start = position
        position += count
        switch storage {
        case .array(let s):
            let base = s.startIndex + start
            return s[base..<(base + count)]
        case .unsafe(let b):
            if count == 0 { return ArraySlice() }
            return ArraySlice(UnsafeBufferPointer(rebasing: b[start..<(start + count)]))
        }
    }

    public mutating func readU8() throws(WireCodecError) -> UInt8 {
        guard position < count else { throw .truncated }
        let b = byteAt(position)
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
        guard remaining >= 2 else { throw .truncated }
        let i = position
        position += 2
        return UInt16(byteAt(i)) | (UInt16(byteAt(i + 1)) << 8)
    }

    public mutating func readU32() throws(WireCodecError) -> UInt32 {
        guard remaining >= 4 else { throw .truncated }
        let i = position
        position += 4
        return UInt32(byteAt(i))
            | (UInt32(byteAt(i + 1)) << 8)
            | (UInt32(byteAt(i + 2)) << 16)
            | (UInt32(byteAt(i + 3)) << 24)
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
        let n = Int(rawLen)
        let start = position
        position += n
        if n == 0 { return [] }
        switch storage {
        case .array(let s):
            let base = s.startIndex + start
            return Array(s[base..<(base + n)])
        case .unsafe(let b):
            return Array(UnsafeBufferPointer(rebasing: b[start..<(start + n)]))
        }
    }

    /// Borrows the next length-prefixed byte slice without allocating or copying into `[UInt8]`.
    public mutating func withReadBytes<R>(_ body: (UnsafeBufferPointer<UInt8>) throws -> R) throws -> R {
        let rawLen = try readU32()
        guard rawLen <= UInt32(wireDefaultMaxBytes) else { throw WireCodecError.lenOverflow }
        guard UInt64(rawLen) <= UInt64(remaining) else { throw WireCodecError.truncated }
        let n = Int(rawLen)
        let start = position
        position += n
        if n == 0 {
            return try body(UnsafeBufferPointer(start: nil, count: 0))
        }
        switch storage {
        case .array(let s):
            let base = s.startIndex + start
            return try s[base..<(base + n)].withUnsafeBufferPointer(body)
        case .unsafe(let b):
            return try body(UnsafeBufferPointer(rebasing: b[start..<(start + n)]))
        }
    }

    public mutating func readStr() throws(WireCodecError) -> String {
        let rawLen = try readU32()
        guard rawLen <= UInt32(wireDefaultMaxBytes) else { throw .lenOverflow }
        guard UInt64(rawLen) <= UInt64(remaining) else { throw .truncated }
        let n = Int(rawLen)
        let start = position
        position += n
        if n == 0 { return "" }
        switch storage {
        case .array(let s):
            let base = s.startIndex + start
            let slice = s[base..<(base + n)]
            guard Utf8.isValid(slice) else { throw .invalidUtf8 }
            return String(decoding: slice, as: UTF8.self)
        case .unsafe(let b):
            let sub = UnsafeBufferPointer(rebasing: b[start..<(start + n)])
            guard Utf8.isValid(UnsafeRawBufferPointer(sub)) else { throw .invalidUtf8 }
            return String(decoding: sub, as: UTF8.self)
        }
    }
}

/// Decodes a raw UTF-8 byte array, throwing `WireCodecError.invalidUtf8` on invalid bytes.
public func nvDecodeRawStr(_ bytes: [UInt8]) throws(WireCodecError) -> String {
    guard Utf8.isValid(bytes[...]) else { throw .invalidUtf8 }
    return String(decoding: bytes, as: UTF8.self)
}

/// Zero-copy borrowed overload decoding a raw UTF-8 buffer directly into a `String`.
public func nvDecodeRawStr(_ bytes: UnsafeBufferPointer<UInt8>) throws(WireCodecError) -> String {
    if bytes.isEmpty { return "" }
    guard Utf8.isValid(UnsafeRawBufferPointer(bytes)) else { throw .invalidUtf8 }
    return String(decoding: bytes, as: UTF8.self)
}

/// Zero-copy borrowed overload decoding a raw UTF-8 `UnsafeRawBufferPointer` directly into a `String`.
public func nvDecodeRawStr(_ bytes: UnsafeRawBufferPointer) throws(WireCodecError) -> String {
    let typed = UnsafeBufferPointer<UInt8>(
        start: bytes.baseAddress?.assumingMemoryBound(to: UInt8.self),
        count: bytes.count
    )
    return try nvDecodeRawStr(typed)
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

/// Zero-copy borrowed overload decoding an `OptRawStr` buffer directly into `String?`.
public func nvDecodeOptRawStr(_ bytes: UnsafeBufferPointer<UInt8>) throws(WireCodecError) -> String? {
    guard !bytes.isEmpty else { throw .truncated }
    let tag = bytes[0]
    if tag == 0 {
        guard bytes.count == 1 else { throw .trailingBytes(bytes.count - 1) }
        return nil
    }
    guard tag == 1 else { throw .badBool(tag) }
    if bytes.count == 1 { return "" }
    let tail = UnsafeBufferPointer(rebasing: bytes[1...])
    guard Utf8.isValid(UnsafeRawBufferPointer(tail)) else { throw .invalidUtf8 }
    return String(decoding: tail, as: UTF8.self)
}

/// Zero-copy borrowed overload decoding an `OptRawStr` `UnsafeRawBufferPointer` directly into `String?`.
public func nvDecodeOptRawStr(_ bytes: UnsafeRawBufferPointer) throws(WireCodecError) -> String? {
    let typed = UnsafeBufferPointer<UInt8>(
        start: bytes.baseAddress?.assumingMemoryBound(to: UInt8.self),
        count: bytes.count
    )
    return try nvDecodeOptRawStr(typed)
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

/// Zero-copy borrowed overload decoding an `OptRawBytes` buffer.
public func nvDecodeOptRawBytes(_ bytes: UnsafeBufferPointer<UInt8>) throws(WireCodecError) -> [UInt8]? {
    guard !bytes.isEmpty else { throw .truncated }
    let tag = bytes[0]
    if tag == 0 {
        guard bytes.count == 1 else { throw .trailingBytes(bytes.count - 1) }
        return nil
    }
    guard tag == 1 else { throw .badBool(tag) }
    if bytes.count == 1 { return [] }
    return Array(UnsafeBufferPointer(rebasing: bytes[1...]))
}

/// Zero-copy borrowed overload decoding an `OptRawBytes` `UnsafeRawBufferPointer`.
public func nvDecodeOptRawBytes(_ bytes: UnsafeRawBufferPointer) throws(WireCodecError) -> [UInt8]? {
    let typed = UnsafeBufferPointer<UInt8>(
        start: bytes.baseAddress?.assumingMemoryBound(to: UInt8.self),
        count: bytes.count
    )
    return try nvDecodeOptRawBytes(typed)
}

/// Encodes an `OptRawStr` payload (`[0]` or `[1, utf8...]`) with a single exact-capacity allocation.
public func nvEncodeOptRawStr(_ value: String?) -> [UInt8] {
    guard var value else { return [0] }
    return value.withUTF8 { utf8 in
        var out: [UInt8] = []
        out.reserveCapacity(1 + utf8.count)
        out.append(1)
        out.append(contentsOf: utf8)
        return out
    }
}

/// Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`) with a single exact-capacity allocation.
public func nvEncodeOptRawBytes(_ value: [UInt8]?) -> [UInt8] {
    guard let value else { return [0] }
    var out: [UInt8] = []
    out.reserveCapacity(1 + value.count)
    out.append(1)
    out.append(contentsOf: value)
    return out
}
