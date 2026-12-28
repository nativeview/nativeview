/// `NvServiceTransport` implementation routing calls through `NvRuntimeApi.invoke_host_service`,
/// `cancel_host_request`, and `set_host_event_callback`.

import CNvAbi
import Foundation
import NativeViewHost

private final class _RouterAsyncRegistry: Sendable {
    static let shared = _RouterAsyncRegistry()

    private struct State {
        var nextId: UInt = 1
        var entries: [UInt: @Sendable (Int32, UnsafeBufferPointer<UInt8>) -> Void] = [:]
    }

    private let state = NvLockedState(State())

    func insert(_ cb: @escaping @Sendable (Int32, UnsafeBufferPointer<UInt8>) -> Void) -> UnsafeMutableRawPointer {
        let id = state.withLock { s -> UInt in
            var id = s.nextId; s.nextId &+= 1; if id == 0 { id = 1; s.nextId = 2 }
            while s.entries[id] != nil { id = s.nextId; s.nextId &+= 1; if id == 0 { id = 1; s.nextId = 2 } }
            s.entries[id] = cb
            return id
        }
        return UnsafeMutableRawPointer(bitPattern: id)!
    }

    func take(_ raw: UnsafeMutableRawPointer?) -> (@Sendable (Int32, UnsafeBufferPointer<UInt8>) -> Void)? {
        guard let raw else { return nil }
        let id = UInt(bitPattern: raw)
        return state.withLock { $0.entries.removeValue(forKey: id) }
    }
}

private final class _RouterEventHubRegistry: Sendable {
    static let shared = _RouterEventHubRegistry()

    private struct WeakBox: @unchecked Sendable {
        weak var transport: NvRuntimeRouterTransport?
    }

    private struct State {
        var nextId: UInt = 1
        var hubs: [UInt: WeakBox] = [:]
    }

    private let state = NvLockedState(State())

    func register(_ transport: NvRuntimeRouterTransport) -> UInt {
        state.withLock { s in
            var id = s.nextId; s.nextId &+= 1; if id == 0 { id = 1; s.nextId = 2 }
            s.hubs[id] = WeakBox(transport: transport)
            return id
        }
    }

    func unregister(_ id: UInt) { _ = state.withLock { $0.hubs.removeValue(forKey: id) } }

    func lookup(_ raw: UnsafeMutableRawPointer?) -> NvRuntimeRouterTransport? {
        guard let raw else { return nil }
        let id = UInt(bitPattern: raw)
        return state.withLock { s in
            guard let box = s.hubs[id] else { return nil }
            guard let transport = box.transport else { s.hubs.removeValue(forKey: id); return nil }
            return transport
        }
    }
}

private let _nvHostOk: Int32 = NV_HOST_OK.rawValue
private let _nvHostPending: Int32 = NV_HOST_PENDING.rawValue
private let _nvHostBufferTooSmall: Int32 = NV_HOST_BUFFER_TOO_SMALL.rawValue
private let _nvHostSchemaMismatch: Int32 = NV_HOST_SCHEMA_MISMATCH.rawValue
private let _nvMaxBufferRetries = 3
private let _nvStackScratchCap = 4096

@inline(__always)
private func _mapHostError(_ rc: Int32) -> Int32 {
    if rc == _nvHostBufferTooSmall || rc >= 0 {
        return ModStatus.internalError.rawValue
    }
    return rc
}

private func _nvRouterOnComplete(
    _ ctx: UnsafeMutableRawPointer?,
    _ reqId: NvHostRequestId,
    _ status: Int32,
    _ payload: NvOwnedBuf
) {
    defer { if let rel = payload.release { rel(payload.release_ctx) } }
    _ = reqId
    guard let cb = _RouterAsyncRegistry.shared.take(ctx) else { return }
    cb(status, UnsafeBufferPointer(start: payload.len > 0 ? payload.ptr : nil, count: payload.len))
}

private func _nvRouterOnEvent(
    _ ctx: UnsafeMutableRawPointer?,
    _ serviceId: NvHostServiceId,
    _ eventId: UInt32,
    _ flags: UInt32,
    _ payload: NvOwnedBuf
) {
    defer { if let rel = payload.release { rel(payload.release_ctx) } }
    guard let transport = _RouterEventHubRegistry.shared.lookup(ctx) else { return }
    let buf = UnsafeBufferPointer(start: payload.len > 0 ? payload.ptr : nil, count: payload.len)
    transport._deliverEventBorrowed(serviceId: serviceId, eventId: eventId, flags: flags, payload: buf)
}

private final class _RouterCancelBox: @unchecked Sendable {
    let state = NvLockedState<(reqId: UInt64, cancelled: Bool)>((0, false))
}

private let _nextSwiftOwnerTag = NvLockedState<UInt64>(1)

private func _allocSwiftOwnerTag() -> UInt64 {
    _nextSwiftOwnerTag.withLock { v in
        var tag = v
        v &+= 1
        if tag == 0 { tag = 1; v = 2 }
        return tag
    }
}

/// `NvServiceTransport` backed by a live `NvRuntimeApi` + `NvRuntimeHandle`.
public final class NvRuntimeRouterTransport: NvDirectDecodeTransport, @unchecked Sendable {
    private let api: UnsafePointer<NvRuntimeApi>
    private let handle: NvRuntimeHandle
    public let ownerTag: UInt64
    public let eventBufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy

    private struct SubscriberEntry {
        let serviceId: UInt32
        let deliver: @Sendable (UInt32, UInt32, UnsafeBufferPointer<UInt8>) -> Void
        let finish: @Sendable () -> Void
        var maxDeliveredSeq: UInt64
    }

    private struct RetainedEntry {
        let seq: UInt64
        let event: NvRawHostEvent
    }

    private struct EventState {
        var hubToken: UInt = 0
        var cbInstalled: Bool = false
        var syncInProgress: Bool = false
        var syncThread: ObjectIdentifier? = nil
        var hookGen: UInt64 = 0
        var shutdown: Bool = false
        var shutdownInProgress: Bool = false
        var shutdownThread: ObjectIdentifier? = nil
        var activeCalls: Int = 0
        var activeThreads: [ObjectIdentifier: Int] = [:]
        var nextSubId: UInt64 = 0
        var retainedSeq: UInt64 = 0
        var subscribers: [UInt64: SubscriberEntry] = [:]
        var retained: [UInt64: RetainedEntry] = [:]
    }

    private let cond = NSCondition()
    private var evState = EventState()
    private let verifiedSchemas = NvLockedState<[UInt32: UInt64]>([:])

    private func isClosed() -> Bool {
        cond.lock(); defer { cond.unlock() }
        return evState.shutdown
    }

    /// Acquires an in-flight call lease on `handle`, returning `false` once `shutdown()` has begun.
    /// Re-entrant calls on a thread already holding a lease succeed while `shutdown()` drains.
    private func beginHandleCall() -> Bool {
        let me = ObjectIdentifier(Thread.current)
        cond.lock(); defer { cond.unlock() }
        let depth = evState.activeThreads[me, default: 0]
        if evState.shutdown && depth == 0 { return false }
        evState.activeCalls += 1
        evState.activeThreads[me] = depth + 1
        return true
    }

    private func endHandleCall() {
        let me = ObjectIdentifier(Thread.current)
        cond.lock()
        evState.activeCalls -= 1
        let nextDepth = evState.activeThreads[me, default: 1] - 1
        if nextDepth <= 0 { evState.activeThreads.removeValue(forKey: me) } else { evState.activeThreads[me] = nextDepth }
        if evState.shutdown { cond.broadcast() }
        cond.unlock()
    }

    public init(
        api: UnsafePointer<NvRuntimeApi>,
        handle: NvRuntimeHandle,
        ownerTag: UInt64? = nil,
        eventBufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded
    ) {
        self.api = api
        self.handle = handle
        self.ownerTag = ownerTag ?? _allocSwiftOwnerTag()
        self.eventBufferingPolicy = eventBufferingPolicy
    }

    deinit { shutdown() }

    public func shutdown() {
        let me = ObjectIdentifier(Thread.current)
        cond.lock()
        let alreadyStarted = evState.shutdown
        let subsToFinish: [@Sendable () -> Void]
        if !alreadyStarted {
            evState.shutdown = true
            evState.shutdownInProgress = true
            evState.shutdownThread = me
            subsToFinish = evState.subscribers.values.map { $0.finish }
            evState.subscribers.removeAll()
            evState.retained.removeAll()
            evState.hookGen &+= 1
        } else {
            subsToFinish = []
        }
        while evState.syncInProgress && evState.syncThread != me { cond.wait() }
        cond.unlock()
        if !alreadyStarted {
            syncEventHook()
            for finish in subsToFinish { finish() }
            if ownerTag != 0 { _ = api.pointee.cancel_host_request(handle, ownerTag, 0) }
            cond.lock()
            evState.shutdownInProgress = false
            evState.shutdownThread = nil
            cond.broadcast()
            cond.unlock()
        }
        cond.lock()
        while (evState.shutdownInProgress && evState.shutdownThread != me)
            || evState.activeCalls > evState.activeThreads[me, default: 0] {
            cond.wait()
        }
        cond.unlock()
    }

    private func syncEventHook() {
        let me = ObjectIdentifier(Thread.current)
        while true {
            cond.lock()
            while evState.syncInProgress {
                if evState.syncThread == me {
                    cond.unlock()
                    return
                }
                cond.wait()
            }
            let want = !evState.shutdown && !evState.subscribers.isEmpty
            if want == evState.cbInstalled {
                cond.unlock()
                return
            }
            evState.syncInProgress = true
            evState.syncThread = me
            let targetGen = evState.hookGen
            var token: UInt = evState.hubToken
            if want && token == 0 {
                token = _RouterEventHubRegistry.shared.register(self)
                evState.hubToken = token
            }
            let clearToken: UInt = (!want && token != 0) ? token : 0
            if !want {
                evState.hubToken = 0
            }
            cond.unlock()

            if want {
                _ = api.pointee.set_host_event_callback(
                    handle, _nvRouterOnEvent, UnsafeMutableRawPointer(bitPattern: token)
                )
            } else {
                _ = api.pointee.set_host_event_callback(handle, nil, nil)
                if clearToken != 0 {
                    _RouterEventHubRegistry.shared.unregister(clearToken)
                }
            }

            cond.lock()
            evState.cbInstalled = want
            evState.syncInProgress = false
            evState.syncThread = nil
            cond.broadcast()
            let nowWant = !evState.shutdown && !evState.subscribers.isEmpty
            let done = (nowWant == evState.cbInstalled && evState.hookGen == targetGen)
            cond.unlock()
            if done {
                return
            }
        }
    }

    private func retryBufferTooSmallDecoded<T>(
        serviceId: UInt32,
        methodId: UInt32,
        request: UnsafeBufferPointer<UInt8>,
        initialNeed: Int,
        decode: (UnsafeBufferPointer<UInt8>) throws -> T
    ) throws -> T {
        var need = initialNeed
        let reqSlice = NvBufferSlice(ptr: request.isEmpty ? nil : request.baseAddress, len: request.count)
        for _ in 0..<_nvMaxBufferRetries {
            guard need > 0 else {
                throw DirectError.status(ModStatus.internalError.rawValue)
            }
            var heapBuf = [UInt8](repeating: 0, count: need)
            var retryLen: Int = 0
            let rc: Int32 = heapBuf.withUnsafeMutableBufferPointer { outPtr in
                api.pointee.invoke_host_service(
                    handle, ownerTag, serviceId, methodId, reqSlice,
                    outPtr.baseAddress, outPtr.count, &retryLen, nil, nil, nil
                )
            }
            if rc == _nvHostOk {
                return try heapBuf.withUnsafeBufferPointer { buf in
                    try decode(UnsafeBufferPointer(rebasing: buf.prefix(retryLen)))
                }
            }
            if rc != _nvHostBufferTooSmall {
                if rc == _nvHostSchemaMismatch && retryLen > 0 {
                    throw DirectError.remote(String(decoding: heapBuf.prefix(retryLen), as: UTF8.self))
                }
                throw DirectError.status(_mapHostError(rc))
            }
            need = retryLen
        }
        throw DirectError.status(ModStatus.internalError.rawValue)
    }

    public func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws {
        guard beginHandleCall() else {
            throw DirectError.status(ModStatus.cancelled.rawValue)
        }
        defer { endHandleCall() }
        let alreadyOk = verifiedSchemas.withLock { $0[serviceId] == schemaHash }
        if alreadyOk { return }
        var req = [UInt8]()
        req.reserveCapacity(8 + serviceName.utf8.count)
        var le = schemaHash.littleEndian
        withUnsafeBytes(of: &le) { req.append(contentsOf: $0) }
        req.append(contentsOf: serviceName.utf8)
        var outLen: Int = 0
        var diag: String? = nil
        let rc: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 1024) { outPtr in
            let status: Int32 = req.withUnsafeBufferPointer { reqPtr in
                let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                return api.pointee.invoke_host_service(
                    handle, ownerTag, serviceId, UInt32(NV_HOST_METHOD_VERIFY_SCHEMA), reqSlice,
                    outPtr.baseAddress, outPtr.count, &outLen, nil, nil, nil
                )
            }
            if status == _nvHostSchemaMismatch && outLen > 0 {
                diag = String(decoding: outPtr.prefix(outLen), as: UTF8.self)
            }
            return status
        }
        if rc == _nvHostSchemaMismatch {
            if let msg = diag { throw DirectError.remote(msg) }
            throw DirectError.status(ModStatus.schemaMismatch.rawValue)
        }
        if rc == _nvHostOk {
            verifiedSchemas.withLock { $0[serviceId] = schemaHash }
        }
    }

    public func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        try request.withUnsafeBufferPointer { reqPtr in
            try invokeSyncDecoded(serviceId: serviceId, methodId: methodId, request: reqPtr) { buf in
                buf.isEmpty ? [] : Array(buf)
            }
        }
    }

    public func invokeSyncDecoded<T>(
        serviceId: UInt32,
        methodId: UInt32,
        request: UnsafeBufferPointer<UInt8>,
        decode: (UnsafeBufferPointer<UInt8>) throws -> T
    ) throws -> T {
        guard beginHandleCall() else {
            throw DirectError.status(ModStatus.cancelled.rawValue)
        }
        defer { endHandleCall() }
        var outLen: Int = 0
        var decoded: T? = nil
        var decodeErr: Error? = nil
        var diag: String? = nil
        let reqSlice = NvBufferSlice(ptr: request.isEmpty ? nil : request.baseAddress, len: request.count)
        let rc: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: _nvStackScratchCap) { outPtr in
            let status = api.pointee.invoke_host_service(
                handle, ownerTag, serviceId, methodId, reqSlice,
                outPtr.baseAddress, outPtr.count, &outLen, nil, nil, nil
            )
            if status == _nvHostOk {
                do {
                    decoded = try decode(UnsafeBufferPointer(start: outLen > 0 ? outPtr.baseAddress : nil, count: outLen))
                } catch {
                    decodeErr = error
                }
            } else if status == _nvHostSchemaMismatch && outLen > 0 {
                diag = String(decoding: outPtr.prefix(outLen), as: UTF8.self)
            }
            return status
        }
        if let err = decodeErr { throw err }
        if let val = decoded { return val }
        if rc == _nvHostBufferTooSmall {
            return try retryBufferTooSmallDecoded(
                serviceId: serviceId, methodId: methodId, request: request, initialNeed: outLen, decode: decode
            )
        }
        if rc == _nvHostSchemaMismatch, let msg = diag { throw DirectError.remote(msg) }
        throw DirectError.status(_mapHostError(rc))
    }

    public func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try await invokeAsyncDecoded(serviceId: serviceId, methodId: methodId, request: request) { buf in
            buf.isEmpty ? [] : Array(buf)
        }
    }

    public func invokeAsyncDecoded<T: Sendable>(
        serviceId: UInt32,
        methodId: UInt32,
        request: some WireBytes,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) throws -> T
    ) async throws -> T {
        if isClosed() || Task.isCancelled {
            throw DirectError.status(ModStatus.cancelled.rawValue)
        }
        let cancelBox = _RouterCancelBox()

        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<T, Error>) in
                if Task.isCancelled || !self.beginHandleCall() {
                    cont.resume(throwing: DirectError.status(ModStatus.cancelled.rawValue))
                    return
                }
                defer { self.endHandleCall() }
                let ctx = _RouterAsyncRegistry.shared.insert { status, buf in
                    if status == _nvHostOk {
                        do { cont.resume(returning: try decode(buf)) } catch { cont.resume(throwing: error) }
                    } else if status == _nvHostSchemaMismatch && !buf.isEmpty {
                        cont.resume(throwing: DirectError.remote(String(decoding: buf, as: UTF8.self)))
                    } else {
                        cont.resume(throwing: DirectError.status(_mapHostError(status)))
                    }
                }
                var outLen: Int = 0
                var reqId: UInt64 = 0
                var syncResult: Result<T, Error>? = nil
                var diag: String? = nil
                let rc: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: _nvStackScratchCap) { outPtr in
                    request.withWireByteBuffer { reqPtr in
                        let reqSlice = NvBufferSlice(ptr: reqPtr.isEmpty ? nil : reqPtr.baseAddress, len: reqPtr.count)
                        let status = self.api.pointee.invoke_host_service(
                            self.handle, self.ownerTag, serviceId, methodId, reqSlice,
                            outPtr.baseAddress, outPtr.count, &outLen, &reqId,
                            _nvRouterOnComplete, ctx
                        )
                        if status == _nvHostOk {
                            do {
                                let view = UnsafeBufferPointer(start: outLen > 0 ? outPtr.baseAddress : nil, count: outLen)
                                syncResult = .success(try decode(view))
                            } catch {
                                syncResult = .failure(error)
                            }
                        } else if status == _nvHostBufferTooSmall {
                            do {
                                syncResult = .success(try self.retryBufferTooSmallDecoded(
                                    serviceId: serviceId, methodId: methodId, request: reqPtr, initialNeed: outLen, decode: decode
                                ))
                            } catch {
                                syncResult = .failure(error)
                            }
                        } else if status == _nvHostSchemaMismatch && outLen > 0 {
                            diag = String(decoding: outPtr.prefix(outLen), as: UTF8.self)
                        }
                        return status
                    }
                }
                if rc == _nvHostPending {
                    let shouldCancelNow = cancelBox.state.withLock { s -> Bool in
                        s.reqId = reqId
                        return s.cancelled
                    }
                    if shouldCancelNow && reqId != 0 && !self.isClosed() {
                        _ = self.api.pointee.cancel_host_request(self.handle, self.ownerTag, reqId)
                    }
                    return
                }
                guard _RouterAsyncRegistry.shared.take(ctx) != nil else { return }
                if let res = syncResult {
                    cont.resume(with: res)
                } else if rc == _nvHostSchemaMismatch, let msg = diag {
                    cont.resume(throwing: DirectError.remote(msg))
                } else {
                    cont.resume(throwing: DirectError.status(_mapHostError(rc)))
                }
            }
        } onCancel: {
            let idToCancel = cancelBox.state.withLock { s -> UInt64 in
                s.cancelled = true
                return s.reqId
            }
            if idToCancel != 0, self.beginHandleCall() {
                defer { self.endHandleCall() }
                _ = self.api.pointee.cancel_host_request(self.handle, self.ownerTag, idToCancel)
            }
        }
    }

    private func _subscribeRaw(
        serviceId: UInt32,
        deliver: @escaping @Sendable (UInt32, UInt32, UnsafeBufferPointer<UInt8>) -> Void,
        finish: @escaping @Sendable () -> Void
    ) -> UInt64? {
        cond.lock()
        if evState.shutdown {
            cond.unlock()
            finish()
            return nil
        }
        evState.nextSubId &+= 1
        let subId = evState.nextSubId
        if !evState.cbInstalled {
            evState.hookGen &+= 1
        }
        evState.subscribers[subId] = SubscriberEntry(
            serviceId: serviceId, deliver: deliver, finish: finish, maxDeliveredSeq: 0
        )
        cond.unlock()

        syncEventHook()

        var toReplay: [NvRawHostEvent] = []
        cond.lock()
        if !evState.shutdown, var sub = evState.subscribers[subId] {
            var maxSeq = sub.maxDeliveredSeq
            for entry in evState.retained.values where entry.event.serviceId == serviceId && entry.seq > sub.maxDeliveredSeq {
                toReplay.append(entry.event)
                if entry.seq > maxSeq { maxSeq = entry.seq }
            }
            if maxSeq != sub.maxDeliveredSeq {
                sub.maxDeliveredSeq = maxSeq
                evState.subscribers[subId] = sub
            }
        }
        cond.unlock()

        for ev in toReplay {
            ev.payload.withUnsafeBufferPointer { buf in deliver(ev.eventId, ev.flags, buf) }
        }
        return subId
    }

    private func _unsubscribeRaw(_ subId: UInt64) {
        cond.lock()
        evState.subscribers.removeValue(forKey: subId)
        if evState.subscribers.isEmpty {
            evState.retained.removeAll()
            evState.hookGen &+= 1
        }
        cond.unlock()
        syncEventHook()
    }

    public func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: eventBufferingPolicy) { continuation in
            guard let subId = _subscribeRaw(
                serviceId: serviceId,
                deliver: { eventId, flags, buf in
                    let bytes = buf.isEmpty ? [] : Array(buf)
                    continuation.yield(NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes))
                },
                finish: { continuation.finish() }
            ) else { return }
            continuation.onTermination = { [weak self] _ in self?._unsubscribeRaw(subId) }
        }
    }

    public func subscribeEventsDecoded<T: Sendable>(
        serviceId: UInt32,
        eventId: UInt32,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) -> T?
    ) -> AsyncThrowingStream<T, Error> {
        AsyncThrowingStream { continuation in
            guard let subId = _subscribeRaw(
                serviceId: serviceId,
                deliver: { evId, _, buf in
                    guard evId == eventId else { return }
                    if let val = decode(buf) { continuation.yield(val) }
                },
                finish: { continuation.finish() }
            ) else { return }
            continuation.onTermination = { [weak self] _ in self?._unsubscribeRaw(subId) }
        }
    }

    fileprivate func _deliverEventBorrowed(
        serviceId: UInt32,
        eventId: UInt32,
        flags: UInt32,
        payload: UnsafeBufferPointer<UInt8>
    ) {
        let isRetained = (flags & nvDirectEventFlagRetained) != 0
        var singleTarget: (@Sendable (UInt32, UInt32, UnsafeBufferPointer<UInt8>) -> Void)? = nil
        var extraTargets: [@Sendable (UInt32, UInt32, UnsafeBufferPointer<UInt8>) -> Void] = []

        cond.lock()
        var seq: UInt64 = 0
        if isRetained {
            evState.retainedSeq &+= 1
            seq = evState.retainedSeq
            let key = (UInt64(serviceId) << 32) | UInt64(eventId)
            let owned = payload.isEmpty ? [] : Array(payload)
            evState.retained[key] = RetainedEntry(
                seq: seq,
                event: NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: owned)
            )
        }
        for (id, var sub) in evState.subscribers where sub.serviceId == serviceId {
            if isRetained && seq > sub.maxDeliveredSeq {
                sub.maxDeliveredSeq = seq
                evState.subscribers[id] = sub
            }
            if singleTarget == nil {
                singleTarget = sub.deliver
            } else {
                extraTargets.append(sub.deliver)
            }
        }
        cond.unlock()

        if let first = singleTarget {
            first(eventId, flags, payload)
            for next in extraTargets { next(eventId, flags, payload) }
        }
    }
}
