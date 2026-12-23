/// Zero-copy contiguous byte view accepted by generated Swift `HybridType::Bytes` parameters
/// and `WireWriter.putBytes`.
///
/// Conformed by raw byte storage (`[UInt8]`, `ArraySlice<UInt8>`, `ContiguousArray<UInt8>`,
/// `Data`, `UnsafeRawBufferPointer`, `UnsafeBufferPointer<UInt8>`) and UTF-8 strings (`String`,
/// `Substring`). Conformances are `@inlinable`, and generated synchronous methods borrow through
/// `withWireByteBuffer` in an `@inlinable` wrapper, so callers in other modules pay no witness-table
/// dispatch and no copy.

import Foundation

public protocol WireBytes {
    /// Borrows a contiguous view of this value's raw bytes for the duration of `body`.
    func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R

    /// Returns an owned `[UInt8]` representation (zero-copy identity for `[UInt8]`).
    func copyWireBytes() -> [UInt8]
}

public extension WireBytes {
    @inlinable
    @inline(__always)
    func withWireByteBuffer<R>(_ body: (UnsafeBufferPointer<UInt8>) throws -> R) rethrows -> R {
        try withWireBytes { raw in
            let typed = UnsafeBufferPointer<UInt8>(
                start: raw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                count: raw.count
            )
            return try body(typed)
        }
    }

    @inlinable
    func copyWireBytes() -> [UInt8] {
        withWireByteBuffer { buf in
            Array(buf)
        }
    }
}

extension Array: WireBytes where Element == UInt8 {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try withUnsafeBytes(body)
    }

    @inlinable
    @inline(__always)
    public func copyWireBytes() -> [UInt8] {
        self
    }
}

extension ArraySlice: WireBytes where Element == UInt8 {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try withUnsafeBytes(body)
    }
}

extension ContiguousArray: WireBytes where Element == UInt8 {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try withUnsafeBytes(body)
    }
}

extension String: WireBytes {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        var copy = self
        return try copy.withUTF8 { buf in
            try body(UnsafeRawBufferPointer(buf))
        }
    }
}

extension Substring: WireBytes {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        var copy = self
        return try copy.withUTF8 { buf in
            try body(UnsafeRawBufferPointer(buf))
        }
    }
}

extension UnsafeRawBufferPointer: WireBytes {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try body(self)
    }
}

extension UnsafeBufferPointer: WireBytes where Element == UInt8 {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try body(UnsafeRawBufferPointer(self))
    }
}

extension Data: WireBytes {
    @inlinable
    @inline(__always)
    public func withWireBytes<R>(_ body: (UnsafeRawBufferPointer) throws -> R) rethrows -> R {
        try withUnsafeBytes(body)
    }
}
