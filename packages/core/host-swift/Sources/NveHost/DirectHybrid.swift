/// Direct-First Hybrid FFI Swift 6 runtime prelude (`ModStatus`, `DirectError`, `HybridRawEnum`,
/// single-shot `DirectAsyncBox`, and strict single-shot `DirectBytesSinkCollector`).

import Foundation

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

    public static func decodeRaw(_ raw: Int32) throws(DirectError) -> ModStatus {
        guard let value = ModStatus(rawValue: raw) else {
            throw .invalidEnum("ModStatus", Int64(raw))
        }
        return value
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

/// Thread-safe, single-shot async completion owner for Swift 6 direct-FFI clients.
/// Prevents double-release, double-delivery, and memory leaks across synchronous completion,
/// background-thread completion, and non-zero (`< 0` or invalid `> 0`) start return codes.
public final class DirectAsyncBox<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var cb: (@Sendable (Result<T, DirectError>) -> Void)?
    private var rawConsumed = false

    public init(_ completion: @escaping @Sendable (Result<T, DirectError>) -> Void) {
        self.cb = completion
    }

    /// Retains `self` as an opaque pointer to pass into C `done_ctx`.
    public func retainRaw() -> UnsafeMutableRawPointer {
        Unmanaged.passRetained(self).toOpaque()
    }

    /// Consumes the retained C `done_ctx` reference at most once inside the `@convention(c)` trampoline.
    public static func takeFromRaw(_ ctx: UnsafeMutableRawPointer) -> DirectAsyncBox<T> {
        let box = Unmanaged<DirectAsyncBox<T>>.fromOpaque(ctx).takeRetainedValue()
        box.lock.lock()
        box.rawConsumed = true
        box.lock.unlock()
        return box
    }

    /// Delivers `result` to the completion handler at most once.
    public func resolve(_ result: Result<T, DirectError>) {
        lock.lock()
        let fn = cb
        cb = nil
        lock.unlock()
        fn?(result)
    }

    /// Finishes the synchronous start call: if `status != 0`, releases `rawCtx` iff the C trampoline
    /// did not already consume it, and resolves the error (`status < 0 ? status : .codec`) once.
    public func finishStart(rawCtx: UnsafeMutableRawPointer, status: Int32) {
        guard status != ModStatus.ok.rawValue else { return }
        let errCode = status < 0 ? status : ModStatus.codec.rawValue
        lock.lock()
        let needRelease = !rawConsumed
        rawConsumed = true
        let fn = cb
        cb = nil
        lock.unlock()
        if needRelease {
            Unmanaged<DirectAsyncBox<T>>.fromOpaque(rawCtx).release()
        }
        fn?(.failure(.status(errCode)))
    }
}

/// Strict single-shot synchronous receiver for C `NveBytesSink` callbacks enforcing Delta 2.1.
public final class DirectBytesSinkCollector {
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
