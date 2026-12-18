/// Direct-First Hybrid FFI Swift 6 runtime prelude (`ModStatus`, `DirectError`, `HybridRawEnum`,
/// single-shot `DirectAsyncBox`, and strict single-shot `DirectBytesSinkCollector`).

import Foundation

/// Signed status codes returned by Direct-First Hybrid FFI functions (`NvModStatus`, `#[repr(i32)]`).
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
public enum DirectError: Error, Equatable, Sendable, LocalizedError, CustomStringConvertible {
    case status(Int32)
    case unavailable(String)
    case remote(String)
    case codec(String)
    case invalidEnum(String, Int64)

    public var statusCode: Int32 {
        switch self {
        case .status(let code): return code
        case .unavailable: return ModStatus.unsupported.rawValue
        case .remote: return ModStatus.errMessage.rawValue
        case .codec, .invalidEnum: return ModStatus.codec.rawValue
        }
    }

    public var description: String {
        switch self {
        case .status(let code): return "DirectError(status: \(code))"
        case .unavailable(let message): return message
        case .remote(let message): return message
        case .codec(let message): return "DirectError(codec: \(message))"
        case .invalidEnum(let name, let raw): return "DirectError(invalidEnum: \(name)(\(raw)))"
        }
    }

    public var errorDescription: String? { description }
}

public extension Result where Failure == DirectError {
    /// The outcome of a throwing host operation: its value, the `DirectError` it threw, or
    /// `ModStatus.internalError` for any other error.
    init(directCatching body: () throws -> Success) {
        do {
            self = .success(try body())
        } catch let err as DirectError {
            self = .failure(err)
        } catch {
            self = .failure(.status(ModStatus.internalError.rawValue))
        }
    }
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

/// Decodes a raw `UInt8` boolean across FFI, rejecting non-canonical bytes `> 1`.
@inline(__always)
public func decodeBoolAbi(_ raw: UInt8) throws(DirectError) -> Bool {
    guard raw <= 1 else {
        throw .status(ModStatus.codec.rawValue)
    }
    return raw != 0
}

private final class _DirectAsyncRegistry: Sendable {
    static let shared = _DirectAsyncRegistry()

    private struct State {
        var nextId: UInt = 1
        var entries: [UInt: AnyObject] = [:]
    }

    private let state = NvLockedState(State())

    func insert(_ box: AnyObject) -> UnsafeMutableRawPointer {
        let id = state.withLock { s -> UInt in
            var id = s.nextId
            s.nextId &+= 1
            if id == 0 {
                id = 1
                s.nextId = 2
            }
            while s.entries[id] != nil {
                id = s.nextId
                s.nextId &+= 1
                if id == 0 {
                    id = 1
                    s.nextId = 2
                }
            }
            s.entries[id] = box
            return id
        }
        return UnsafeMutableRawPointer(bitPattern: id)!
    }

    func take(_ ctx: UnsafeMutableRawPointer) -> AnyObject? {
        let id = UInt(bitPattern: ctx)
        return state.withLockUnchecked { $0.entries.removeValue(forKey: id) }
    }
}

/// Thread-safe, single-shot async completion owner for Swift 6 direct-FFI clients.
/// Uses an integer-handle registry (never dereferencing raw pointers across C `done_ctx`) so
/// concurrent `takeFromRaw` + `finishStart`, duplicate completions, and late foreign callbacks
/// are 100% double-release/UAF-free and leak-free.
public final class DirectAsyncBox<T: Sendable>: Sendable {
    private let cb: NvLockedState<(@Sendable (Result<T, DirectError>) -> Void)?>

    public init(_ completion: @escaping @Sendable (Result<T, DirectError>) -> Void) {
        self.cb = NvLockedState(completion)
    }

    /// Registers `self` in the process-wide integer-ID table and returns its opaque handle for C `done_ctx`.
    public func retainRaw() -> UnsafeMutableRawPointer {
        _DirectAsyncRegistry.shared.insert(self)
    }

    /// Atomically claims and removes the box for `ctx` at most once inside the `@convention(c)` trampoline.
    /// Returns `nil` if `finishStart` or a prior trampoline call already claimed `ctx`.
    public static func takeFromRaw(_ ctx: UnsafeMutableRawPointer) -> DirectAsyncBox<T>? {
        _DirectAsyncRegistry.shared.take(ctx) as? DirectAsyncBox<T>
    }

    /// Delivers `result` to the completion handler at most once.
    public func resolve(_ result: Result<T, DirectError>) {
        let fn = cb.withLock { current -> (@Sendable (Result<T, DirectError>) -> Void)? in
            let fn = current
            current = nil
            return fn
        }
        fn?(result)
    }

    /// Finishes the synchronous start call: if `status != 0`, claims `rawCtx` iff the C trampoline
    /// did not already claim it, and resolves the error (`status < 0 ? status : .codec`) once.
    public func finishStart(rawCtx: UnsafeMutableRawPointer, status: Int32) {
        guard status != ModStatus.ok.rawValue else { return }
        let errCode = status < 0 ? status : ModStatus.codec.rawValue
        guard _DirectAsyncRegistry.shared.take(rawCtx) != nil else { return }
        resolve(.failure(.status(errCode)))
    }
}

/// Strict single-shot synchronous receiver for C `NvBytesSink` callbacks enforcing Delta 2.1.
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

/// C-callable `NvBytesSink` trampoline writing into a `DirectBytesSinkCollector` passed via `Unmanaged`.
public let directBytesSinkTrampoline: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { ctx, ptr, len in
    guard let ctx else { return }
    let collector = Unmanaged<DirectBytesSinkCollector>.fromOpaque(ctx).takeUnretainedValue()
    collector.receive(ptr: ptr, len: len)
}

// MARK: - Direct-First Phase 5 (`#[batchable]`) Command-Buffer Runtime Support

private let _batchGenCounter = NvLockedState<UInt32>(1)

/// Allocates a process-unique non-zero batch generation token (`0` is skipped on wrap).
public func nextBatchGen() -> UInt32 {
    _batchGenCounter.withLock { next in
        var g = next
        next &+= 1
        if g == 0 {
            g = 1
            next = 2
        }
        return g
    }
}

/// Returns `true` for protocol-level `NvModStatus` failure codes (`Codec`, `SchemaMismatch`, `NullHandle`, `InternalError`).
@inline(__always)
public func isBatchProtocolStatus(_ status: Int32) -> Bool {
    status == ModStatus.codec.rawValue
        || status == ModStatus.schemaMismatch.rawValue
        || status == ModStatus.nullHandle.rawValue
        || status == ModStatus.internalError.rawValue
}

/// Lossless fail-fast error returned by generated Swift 6 `#[batchable]` clients, hosts, and reply readers.
public enum BatchError: Error, Equatable, Sendable {
    case protocolError(opIndex: UInt32?, status: Int32, detail: String? = nil)
    case opFailed(opIndex: UInt32, status: Int32, detail: String? = nil)
    case wrongBatch
    case codec(String)
    case overflow(String)

    public var statusCode: Int32 {
        switch self {
        case .protocolError(_, let status, _): return status
        case .opFailed(_, let status, _): return status
        case .wrongBatch, .codec, .overflow: return ModStatus.codec.rawValue
        }
    }

    public var opIndex: UInt32? {
        switch self {
        case .protocolError(let opIndex, _, _): return opIndex
        case .opFailed(let opIndex, _, _): return opIndex
        case .wrongBatch, .codec, .overflow: return nil
        }
    }

    public var detail: String? {
        switch self {
        case .protocolError(_, _, let detail): return detail
        case .opFailed(_, _, let detail): return detail
        case .wrongBatch: return "batch reply token does not match this batch"
        case .codec(let msg): return msg
        case .overflow(let msg): return msg
        }
    }

    public var isWrongBatch: Bool {
        if case .wrongBatch = self { return true }
        return false
    }

    /// Strips any op-level index for batch-lifecycle failures (`beginBatch`/`endBatch`, Patch D.2).
    public func withoutOpIndex() -> BatchError {
        switch self {
        case .protocolError(_, let status, let detail):
            return .protocolError(opIndex: nil, status: status, detail: detail)
        case .opFailed(_, let status, let detail):
            return .protocolError(opIndex: nil, status: status, detail: detail)
        case .wrongBatch, .codec, .overflow:
            return self
        }
    }
}

/// Typed, zero-allocation handle indexing one non-void reply inside a `BatchReplyTable`.
public struct BatchReplyToken<T: Sendable>: Sendable {
    public let replyIdx: UInt32
    public let batchGen: UInt32
    public let expectedOpcode: UInt16
    let decode: @Sendable (inout WireReader) throws(WireCodecError) -> T

    public init(
        replyIdx: UInt32,
        batchGen: UInt32,
        expectedOpcode: UInt16,
        decode: @escaping @Sendable (inout WireReader) throws(WireCodecError) -> T
    ) {
        self.replyIdx = replyIdx
        self.batchGen = batchGen
        self.expectedOpcode = expectedOpcode
        self.decode = decode
    }
}

@inline(__always)
private func _readLeU32At(_ bytes: [UInt8], offset: Int) -> UInt32? {
    guard offset >= 0, offset <= bytes.count, bytes.count - offset >= 4 else { return nil }
    return UInt32(bytes[offset])
        | (UInt32(bytes[offset + 1]) << 8)
        | (UInt32(bytes[offset + 2]) << 16)
        | (UInt32(bytes[offset + 3]) << 24)
}

/// Validated trailer-indexed batch reply buffer supporting O(1) typed random-access reads.
public struct BatchReplyTable: Sendable {
    public let rawBytes: [UInt8]
    private let trailerStart: Int
    public let replyCount: UInt32
    public let batchGen: UInt32

    private init(rawBytes: [UInt8], trailerStart: Int, replyCount: UInt32, batchGen: UInt32) {
        self.rawBytes = rawBytes
        self.trailerStart = trailerStart
        self.replyCount = replyCount
        self.batchGen = batchGen
    }

    public static func empty(batchGen: UInt32) -> BatchReplyTable {
        BatchReplyTable(rawBytes: [], trailerStart: 0, replyCount: 0, batchGen: batchGen)
    }

    /// Validates `bytes` in a single pass enforcing `actualReplyCount == expectedReplies`,
    /// `<= nvDirectBatchMaxBytes`, overflow-proof trailer bounds, and monotonic offsets.
    public static func parse(
        _ bytes: [UInt8],
        batchGen: UInt32,
        expectedReplies: UInt32
    ) throws(BatchError) -> BatchReplyTable {
        guard bytes.count <= Int(nvDirectBatchMaxBytes) else {
            throw .codec("batch reply buffer exceeds max bytes")
        }
        if bytes.isEmpty {
            if expectedReplies == 0 {
                return .empty(batchGen: batchGen)
            }
            throw .codec("missing batch reply trailer")
        }
        guard expectedReplies > 0, bytes.count >= 12 else {
            throw .codec("unexpected or truncated batch reply buffer")
        }
        guard let replyCount = _readLeU32At(bytes, offset: bytes.count - 4),
              replyCount > 0,
              replyCount <= nvDirectBatchMaxOps,
              replyCount == expectedReplies else {
            throw .codec("batch reply count mismatch")
        }
        let trailerBytes = (Int(replyCount) + 2) * 4
        guard trailerBytes <= bytes.count else {
            throw .codec("batch reply trailer exceeds buffer")
        }
        let trailerStart = bytes.count - trailerBytes
        guard let firstOff = _readLeU32At(bytes, offset: trailerStart), firstOff == 0 else {
            throw .codec("invalid initial batch reply offset")
        }
        var prev: UInt32 = 0
        for i in 0..<Int(replyCount) {
            guard let next = _readLeU32At(bytes, offset: trailerStart + (i + 1) * 4),
                  UInt64(next) >= UInt64(prev) + 2,
                  UInt64(next) <= UInt64(trailerStart) else {
                throw .codec("non-monotonic batch reply offset")
            }
            prev = next
        }
        guard Int(prev) == trailerStart else {
            throw .codec("batch reply end offset mismatch")
        }
        return BatchReplyTable(
            rawBytes: bytes,
            trailerStart: trailerStart,
            replyCount: replyCount,
            batchGen: batchGen
        )
    }

    public var count: Int { Int(replyCount) }
    public var isEmpty: Bool { replyCount == 0 }

    public func read<T: Sendable>(_ token: BatchReplyToken<T>) throws(BatchError) -> T {
        guard token.batchGen == batchGen else {
            throw .wrongBatch
        }
        guard token.replyIdx < replyCount else {
            throw .codec("batch reply token out of bounds")
        }
        let idx = Int(token.replyIdx)
        guard let start = _readLeU32At(rawBytes, offset: trailerStart + idx * 4),
              let end = _readLeU32At(rawBytes, offset: trailerStart + (idx + 1) * 4),
              end >= start,
              Int(end) <= trailerStart else {
            throw .codec("corrupt batch reply offset slot")
        }
        var reader = WireReader(rawBytes[Int(start)..<Int(end)])
        let opcode: UInt16
        do {
            opcode = try reader.readU16()
        } catch {
            throw .codec("truncated batch reply opcode")
        }
        guard opcode == token.expectedOpcode else {
            throw .codec("batch reply opcode mismatch")
        }
        do {
            let value = try token.decode(&reader)
            try reader.requireEnd()
            return value
        } catch {
            throw .codec("batch reply payload decode failed")
        }
    }

    public func get<T: Sendable>(_ token: BatchReplyToken<T>) throws(BatchError) -> T {
        try read(token)
    }
}

/// Single-pass trailer-indexed batch reply encoder for Swift 6 hosts.
public struct BatchReplyWriter: Sendable {
    private var writer: WireWriter
    private var offsets: [UInt32] = []
    private var finished: Bool = false
    private var failed: Bool = false

    public init(capacity: Int = 256) {
        self.writer = WireWriter(capacity: capacity)
    }

    public var replyCount: Int { offsets.count }

    public mutating func writeReply(
        opcode: UInt16,
        _ encode: (inout WireWriter) throws -> Void
    ) throws(WireCodecError) {
        guard !failed, !finished else {
            failed = true
            throw .lenOverflow
        }
        guard offsets.count < Int(nvDirectBatchMaxOps),
              writer.bytes.count <= Int(nvDirectBatchMaxBytes) else {
            failed = true
            throw .lenOverflow
        }
        offsets.append(UInt32(writer.bytes.count))
        writer.putU16(opcode)
        do {
            try encode(&writer)
        } catch let err as WireCodecError {
            failed = true
            throw err
        } catch {
            failed = true
            throw .lenOverflow
        }
        guard writer.bytes.count <= Int(nvDirectBatchMaxBytes) else {
            failed = true
            throw .lenOverflow
        }
    }

    public mutating func finish() throws(WireCodecError) -> [UInt8] {
        guard !failed else { throw .lenOverflow }
        if !finished {
            finished = true
            if !offsets.isEmpty {
                let trailerStart = writer.bytes.count
                let trailerBytes = (offsets.count + 2) * 4
                guard trailerStart <= Int(nvDirectBatchMaxBytes),
                      trailerBytes <= Int(nvDirectBatchMaxBytes) - trailerStart else {
                    failed = true
                    throw .lenOverflow
                }
                for off in offsets {
                    writer.putU32(off)
                }
                writer.putU32(UInt32(trailerStart))
                writer.putU32(UInt32(offsets.count))
            }
        }
        return writer.bytes
    }
}

/// Writes the 16-byte `#[batchable]` command-buffer header `[version=1, flags=0, reserved=0, op_count, schema_hash]`.
public func writeBatchHeader(into w: inout WireWriter, opCount: UInt32, schemaHash: UInt64) {
    w.putU8(UInt8(truncatingIfNeeded: nvDirectBatchVersion))
    w.putU8(0)
    w.putU16(0)
    w.putU32(opCount)
    w.putU64(schemaHash)
}

/// Validates and parses the 16-byte `#[batchable]` command-buffer header.
public func readBatchHeader(
    _ cmds: [UInt8],
    expectedSchemaHash: UInt64
) throws(BatchError) -> (opCount: UInt32, reader: WireReader) {
    guard cmds.count <= Int(nvDirectBatchMaxBytes) else {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "batch exceeds max bytes")
    }
    if cmds.isEmpty {
        return (0, WireReader([]))
    }
    guard cmds.count >= Int(nvDirectBatchHeaderSize) else {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "truncated batch header")
    }
    var r = WireReader(cmds)
    let version: UInt8
    let flags: UInt8
    let reserved: UInt16
    let opCount: UInt32
    let schemaHash: UInt64
    do {
        version = try r.readU8()
        flags = try r.readU8()
        reserved = try r.readU16()
        opCount = try r.readU32()
        schemaHash = try r.readU64()
    } catch {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "corrupt batch header")
    }
    guard UInt32(version) == nvDirectBatchVersion, flags == 0, reserved == 0 else {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "invalid batch header flags")
    }
    guard schemaHash == expectedSchemaHash else {
        throw .protocolError(opIndex: nil, status: ModStatus.schemaMismatch.rawValue, detail: "batch schema hash mismatch")
    }
    guard opCount <= nvDirectBatchMaxOps,
          UInt64(opCount) * 2 <= UInt64(r.remaining) else {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "invalid batch op count")
    }
    if opCount == 0 && r.remaining != 0 {
        throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: "trailing bytes on empty batch")
    }
    return (opCount, r)
}
