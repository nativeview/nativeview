/// Direct-First Hybrid FFI Swift 6 runtime prelude (`ModStatus`, `DirectError`, `HybridRawEnum`,
/// and strict single-shot `DirectBytesSinkCollector`).

/// Signed status codes returned by Direct-First Hybrid FFI functions (`NveModStatus`, `#[repr(i32)]`).
public enum ModStatus: Int32, Hashable, Sendable {
    case ok = 0
    case okNone = 1
    case errMessage = -1
    case unsupported = -2
    case permissionDenied = -3
    case invalidArg = -4
    case notFound = -5
    case cancelled = -6
    case ioError = -7
    case internalError = -8
    case schemaMismatch = -9
    case nullHandle = -10
    case codec = -11

    public static func fromCode(_ raw: Int32) -> ModStatus {
        ModStatus(rawValue: raw) ?? .internalError
    }
}

/// Errors surfaced by generated Swift Direct-First clients and host bridges.
public enum DirectError: Error, Equatable, Sendable {
    case status(Int32)
    case remote(String)
    case codec(String)
    case invalidEnum(String, Int64)
}

/// A generated hybrid enum with any integer representation (`UInt8`, `UInt16`, `UInt32`, `Int32`).
public protocol HybridRawEnum: RawRepresentable, Hashable, Sendable where RawValue: FixedWidthInteger {}

extension HybridRawEnum {
    public static func decodeRaw(_ raw: RawValue) throws(DirectError) -> Self {
        guard let value = Self(rawValue: raw) else {
            throw .invalidEnum(String(describing: Self.self), Int64(raw))
        }
        return value
    }

    public static func decodeBinRaw(_ raw: Int64) throws(HybridError) -> Self {
        guard let exact = RawValue(exactly: raw), let value = Self(rawValue: exact) else {
            throw .invalidEnum(String(describing: Self.self), UInt32(truncatingIfNeeded: raw))
        }
        return value
    }
}

/// Strict single-shot receiver for C `NveBytesSink` callbacks enforcing Delta 2.1.
public final class DirectBytesSinkCollector: @unchecked Sendable {
    public private(set) var bytes: [UInt8] = []
    public private(set) var called: Bool = false
    public private(set) var violated: Bool = false
    private var inFlight: Bool = false

    public init() {}

    public func receive(ptr: UnsafePointer<UInt8>?, len: Int) {
        if inFlight || called || len < 0 || (len > 0 && ptr == nil) {
            violated = true
            return
        }
        inFlight = true
        called = true
        if len > 0, let ptr {
            bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
        }
        inFlight = false
    }

    public func decodeString() throws(DirectError) -> String {
        guard Utf8.isValid(bytes) else {
            throw .codec("direct FFI sink returned invalid UTF-8")
        }
        return String(decoding: bytes, as: UTF8.self)
    }
}

/// C-callable `NveBytesSink` trampoline writing into a `DirectBytesSinkCollector` passed via `Unmanaged`.
public let directBytesSinkTrampoline: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { ctx, ptr, len in
    guard let ctx else { return }
    let collector = Unmanaged<DirectBytesSinkCollector>.fromOpaque(ctx).takeUnretainedValue()
    collector.receive(ptr: ptr, len: len)
}
