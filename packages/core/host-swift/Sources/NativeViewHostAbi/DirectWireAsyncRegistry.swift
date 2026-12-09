/// Process-wide cancellation-safe `Option<T>` async wire adapter for Swift `wireToDirect` bridges.

import CNvAbi
import Foundation
import NativeViewHost

public final class DirectWireOptionAsyncRegistry: Sendable {
    public static let shared = DirectWireOptionAsyncRegistry()

    private struct Entry: Sendable {
        let onDone: NvAsyncBytesDone
        let doneCtxBits: Int
    }

    private let entries = NvLockedState<[UInt64: Entry]>([:])

    private init() {}

    public func insert(
        requestId: UInt64,
        onDone: NvAsyncBytesDone,
        doneCtx: UnsafeMutableRawPointer?
    ) {
        entries.withLock {
            $0[requestId] = Entry(onDone: onDone, doneCtxBits: Int(bitPattern: doneCtx))
        }
    }

    public func cancel(requestId: UInt64) {
        entries.withLock { _ = $0.removeValue(forKey: requestId) }
    }

    private func take(requestId: UInt64) -> Entry? {
        entries.withLock { $0.removeValue(forKey: requestId) }
    }

    public static let trampoline: NvAsyncBytesDone = { _, requestId, status, ptr, len in
        guard let entry = DirectWireOptionAsyncRegistry.shared.take(requestId: requestId) else {
            return
        }
        let ctx = UnsafeMutableRawPointer(bitPattern: entry.doneCtxBits)
        if status == ModStatus.okNone.rawValue {
            let none: [UInt8] = [0]
            none.withUnsafeBufferPointer { b in
                entry.onDone(ctx, requestId, ModStatus.ok.rawValue, b.baseAddress, 1)
            }
            return
        }
        if status < 0 {
            if len > 0, let ptr {
                entry.onDone(ctx, requestId, status, ptr, len)
            } else {
                entry.onDone(ctx, requestId, status, nil, 0)
            }
            return
        }
        if status != ModStatus.ok.rawValue || len < 0 || (len > 0 && ptr == nil) {
            entry.onDone(ctx, requestId, ModStatus.codec.rawValue, nil, 0)
            return
        }
        var framed = [UInt8]()
        framed.reserveCapacity(1 + len)
        framed.append(1)
        if len > 0, let ptr {
            framed.append(contentsOf: UnsafeBufferPointer(start: ptr, count: len))
        }
        framed.withUnsafeBufferPointer { b in
            entry.onDone(ctx, requestId, ModStatus.ok.rawValue, b.baseAddress, b.count)
        }
    }
}
