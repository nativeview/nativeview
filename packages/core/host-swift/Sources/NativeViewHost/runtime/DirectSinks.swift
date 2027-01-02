/// Synchronous Direct-FFI `NvBytesSink` receivers (both zero-allocation stack-borrowing
/// `withDirectBytes` / `withDirectBufferedBytes` and convenience `DirectBytesSinkCollector`)
/// plus stack-backed single-byte / prefixed-byte helpers.

import Foundation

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

// MARK: - Zero-Allocation Borrowing & Stack-Buffered Direct-FFI Sinks

private struct _InlineU8x16 {
    var v: (UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8,
            UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8) = (
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
    )
}

private struct _InlineU8x64 {
    var b: (_InlineU8x16, _InlineU8x16, _InlineU8x16, _InlineU8x16) = (
        _InlineU8x16(), _InlineU8x16(), _InlineU8x16(), _InlineU8x16()
    )
}

private struct _InlineStack512 {
    var b: (_InlineU8x64, _InlineU8x64, _InlineU8x64, _InlineU8x64,
            _InlineU8x64, _InlineU8x64, _InlineU8x64, _InlineU8x64) = (
        _InlineU8x64(), _InlineU8x64(), _InlineU8x64(), _InlineU8x64(),
        _InlineU8x64(), _InlineU8x64(), _InlineU8x64(), _InlineU8x64()
    )
}

/// Invokes `body` with a single-byte stack pointer `[byte]` (zero heap allocations).
@inline(__always)
public func withStackByte<R, E: Error>(
    _ byte: UInt8,
    _ body: (UnsafePointer<UInt8>) throws(E) -> R
) throws(E) -> R {
    var b = byte
    return try withUnsafePointer(to: &b) { (p) throws(E) -> R in
        try body(p)
    }
}

/// Invokes `body` with `[prefix, ptr[0..<len]]`, using a 512-byte inline stack buffer when
/// `len <= 511` (zero heap allocations) and a single temporary allocation for larger payloads.
@inline(__always)
public func withPrefixedBytes<R, E: Error>(
    _ prefix: UInt8,
    ptr: UnsafePointer<UInt8>?,
    len: Int,
    _ body: (UnsafePointer<UInt8>, Int) throws(E) -> R
) throws(E) -> R {
    let total = 1 + len
    if total <= 512 {
        var stack = _InlineStack512()
        return try withUnsafeMutableBytes(of: &stack) { (raw) throws(E) -> R in
            let dst = raw.baseAddress!.assumingMemoryBound(to: UInt8.self)
            dst[0] = prefix
            if len > 0, let ptr {
                dst.advanced(by: 1).update(from: ptr, count: len)
            }
            return try body(UnsafePointer(dst), total)
        }
    }
    let result: Result<R, E> = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: total) { buf in
        let dst = buf.baseAddress!
        dst[0] = prefix
        if len > 0, let ptr {
            dst.advanced(by: 1).update(from: ptr, count: len)
        }
        do throws(E) {
            return .success(try body(UnsafePointer(dst), total))
        } catch {
            return .failure(error)
        }
    }
    switch result {
    case .success(let value): return value
    case .failure(let error): throw error
    }
}

/// Outcome metadata of a strict single-shot synchronous `NvBytesSink` invocation.
public struct DirectBytesSinkState: Sendable, Equatable {
    public let called: Bool
    public let violated: Bool

    @inline(__always)
    public init(called: Bool, violated: Bool) {
        self.called = called
        self.violated = violated
    }
}

private struct _DirectRawSinkBox {
    var called: Bool = false
    var violated: Bool = false
    var inFlight: Bool = false
    var statePtr: UnsafeMutableRawPointer?
    var consume: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void
}

private let _directRawSinkTrampoline: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { ctx, ptr, len in
    guard let ctx else { return }
    let box = ctx.assumingMemoryBound(to: _DirectRawSinkBox.self)
    if box.pointee.inFlight || box.pointee.called || len < 0 || (len > 0 && ptr == nil) {
        box.pointee.violated = true
        return
    }
    box.pointee.inFlight = true
    box.pointee.called = true
    box.pointee.consume(box.pointee.statePtr, len > 0 ? ptr : nil, len)
    box.pointee.inFlight = false
}

/// Runs `invoke` with a stack-allocated, strict single-shot C `NvBytesSink` enforcing Delta 2.1
/// that forwards `(state, ptr, len)` to a `@convention(c)` consumer inline (zero heap allocations).
@inline(__always)
public func withDirectBytes<State, R, E: Error>(
    state: inout State,
    onBytes: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
    _ invoke: (
        @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        UnsafeMutableRawPointer
    ) throws(E) -> R
) throws(E) -> (result: R, sink: DirectBytesSinkState) {
    try withUnsafeMutablePointer(to: &state) { (statePtr) throws(E) -> (result: R, sink: DirectBytesSinkState) in
        var box = _DirectRawSinkBox(statePtr: UnsafeMutableRawPointer(statePtr), consume: onBytes)
        let result = try withUnsafeMutablePointer(to: &box) { (ptr) throws(E) -> R in
            try invoke(_directRawSinkTrampoline, UnsafeMutableRawPointer(ptr))
        }
        return (result, DirectBytesSinkState(called: box.called, violated: box.violated))
    }
}

/// Runs `invoke` with a stack-allocated, strict single-shot C `NvBytesSink` that enforces Delta 2.1
/// protocol checks and discards delivered bytes (zero heap allocations, zero copies).
@inline(__always)
public func withDirectDiscardBytes<R, E: Error>(
    _ invoke: (
        @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        UnsafeMutableRawPointer
    ) throws(E) -> R
) throws(E) -> (result: R, sink: DirectBytesSinkState) {
    var box = _DirectRawSinkBox(statePtr: nil, consume: { _, _, _ in })
    let result = try withUnsafeMutablePointer(to: &box) { (ptr) throws(E) -> R in
        try invoke(_directRawSinkTrampoline, UnsafeMutableRawPointer(ptr))
    }
    return (result, DirectBytesSinkState(called: box.called, violated: box.violated))
}

private struct _DirectStringDecodeState {
    var value: String = ""
    var badUtf8: Bool = false
}

private let _directStringConsume: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { statePtr, ptr, len in
    guard let statePtr, len > 0, let ptr else { return }
    let st = statePtr.assumingMemoryBound(to: _DirectStringDecodeState.self)
    let buf = UnsafeBufferPointer(start: ptr, count: len)
    if Utf8.isValid(UnsafeRawBufferPointer(buf)) {
        st.pointee.value = String(decoding: buf, as: UTF8.self)
    } else {
        st.pointee.badUtf8 = true
    }
}

/// Runs `invoke` with a stack-allocated, strict single-shot C `NvBytesSink` that decodes a UTF-8
/// `String` directly from the borrowed native slice (zero heap allocations when unused or empty;
/// zero intermediate `[UInt8]` copy when non-empty).
@inline(__always)
public func withDirectStringBytes<R, E: Error>(
    _ invoke: (
        @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        UnsafeMutableRawPointer
    ) throws(E) -> R
) throws(E) -> (result: R, sink: DirectBytesSinkState, value: String, badUtf8: Bool) {
    var state = _DirectStringDecodeState()
    let (result, sink) = try withDirectBytes(state: &state, onBytes: _directStringConsume, invoke)
    return (result, sink, state.value, state.badUtf8)
}

private let _directOwnedBytesConsume: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { statePtr, ptr, len in
    guard let statePtr, len > 0, let ptr else { return }
    let dst = statePtr.assumingMemoryBound(to: [UInt8].self)
    dst.pointee = Array(UnsafeBufferPointer(start: ptr, count: len))
}

/// Runs `invoke` with a stack-allocated, strict single-shot C `NvBytesSink` that copies delivered
/// bytes once into `[UInt8]` (zero heap allocations when unused or empty; zero sink class allocation).
@inline(__always)
public func withDirectOwnedBytes<R, E: Error>(
    _ invoke: (
        @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        UnsafeMutableRawPointer
    ) throws(E) -> R
) throws(E) -> (result: R, sink: DirectBytesSinkState, bytes: [UInt8]) {
    var bytes: [UInt8] = []
    let (result, sink) = try withDirectBytes(state: &bytes, onBytes: _directOwnedBytesConsume, invoke)
    return (result, sink, bytes)
}

private struct _DirectBufferedSinkBox {
    var called: Bool = false
    var violated: Bool = false
    var inFlight: Bool = false
    let prefix: UInt8?
    var inlineBuf = _InlineStack512()
    var inlineLen: Int = 0
    var heapBuf: [UInt8] = []
    var useHeap: Bool = false

    mutating func receive(ptr: UnsafePointer<UInt8>?, len: Int) {
        if inFlight || called || len < 0 || (len > 0 && ptr == nil) {
            violated = true
            return
        }
        inFlight = true
        called = true
        let total = len + (prefix != nil ? 1 : 0)
        if total <= 512 {
            inlineLen = total
            withUnsafeMutableBytes(of: &inlineBuf) { raw in
                let dst = raw.baseAddress!.assumingMemoryBound(to: UInt8.self)
                var off = 0
                if let prefix {
                    dst[0] = prefix
                    off = 1
                }
                if len > 0, let ptr {
                    dst.advanced(by: off).update(from: ptr, count: len)
                }
            }
        } else {
            useHeap = true
            heapBuf.reserveCapacity(total)
            if let prefix {
                heapBuf.append(prefix)
            }
            if len > 0, let ptr {
                heapBuf.append(contentsOf: UnsafeBufferPointer(start: ptr, count: len))
            }
        }
        inFlight = false
    }
}

private let _directBufferedSinkTrampoline: @convention(c) (
    UnsafeMutableRawPointer?,
    UnsafePointer<UInt8>?,
    Int
) -> Void = { ctx, ptr, len in
    guard let ctx else { return }
    let box = ctx.assumingMemoryBound(to: _DirectBufferedSinkBox.self)
    box.pointee.receive(ptr: ptr, len: len)
}

/// Runs `invoke` with a stack-allocated, strict single-shot C `NvBytesSink` that captures the
/// delivered slice (optionally prepending `prefix` at byte 0) into a 512-byte inline stack buffer
/// (zero heap allocations for `len + (prefix != nil ? 1 : 0) <= 512`) or a single exact-sized
/// `[UInt8]` for larger payloads, then passes `(result, state, bytes)` to `finish`.
@inline(__always)
public func withDirectBufferedBytes<R, Out, E: Error>(
    prefix: UInt8? = nil,
    _ invoke: (
        @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void,
        UnsafeMutableRawPointer
    ) throws(E) -> R,
    finish: (R, DirectBytesSinkState, UnsafeBufferPointer<UInt8>) throws(E) -> Out
) throws(E) -> Out {
    var box = _DirectBufferedSinkBox(prefix: prefix)
    let result = try withUnsafeMutablePointer(to: &box) { (ptr) throws(E) -> R in
        try invoke(_directBufferedSinkTrampoline, UnsafeMutableRawPointer(ptr))
    }
    let state = DirectBytesSinkState(called: box.called, violated: box.violated)
    if box.useHeap {
        return try box.heapBuf.withUnsafeBufferPointer { (buf) throws(E) -> Out in
            try finish(result, state, buf)
        }
    }
    if box.inlineLen == 0 {
        return try finish(result, state, UnsafeBufferPointer(start: nil, count: 0))
    }
    let count = box.inlineLen
    return try withUnsafeBytes(of: &box.inlineBuf) { (raw) throws(E) -> Out in
        let ptr = raw.baseAddress!.assumingMemoryBound(to: UInt8.self)
        return try finish(result, state, UnsafeBufferPointer(start: ptr, count: count))
    }
}
