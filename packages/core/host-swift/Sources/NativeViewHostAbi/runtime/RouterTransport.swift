/// `NvServiceTransport` implementation routing calls through `NvRuntimeApi.invoke_host_service`,
/// `cancel_host_request`, and `set_host_event_callback`.

import CNvAbi
import Foundation
import NativeViewHost

private final class _RouterAsyncRegistry: Sendable {
    static let shared = _RouterAsyncRegistry()

    private struct State {
        var nextId: UInt = 1
        var entries: [UInt: @Sendable (Result<[UInt8], DirectError>) -> Void] = [:]
    }

    private let state = NvLockedState(State())

    func insert(_ cb: @escaping @Sendable (Result<[UInt8], DirectError>) -> Void) -> UnsafeMutableRawPointer {
        let id = state.withLock { s -> UInt in
            var id = s.nextId
            s.nextId &+= 1
            if id == 0 { id = 1; s.nextId = 2 }
            while s.entries[id] != nil {
                id = s.nextId
                s.nextId &+= 1
                if id == 0 { id = 1; s.nextId = 2 }
            }
            s.entries[id] = cb
            return id
        }
        return UnsafeMutableRawPointer(bitPattern: id)!
    }

    func take(_ raw: UnsafeMutableRawPointer?) -> (@Sendable (Result<[UInt8], DirectError>) -> Void)? {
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
            var id = s.nextId
            s.nextId &+= 1
            if id == 0 { id = 1; s.nextId = 2 }
            s.hubs[id] = WeakBox(transport: transport)
            return id
        }
    }

    func unregister(_ id: UInt) {
        _ = state.withLock { $0.hubs.removeValue(forKey: id) }
    }

    func lookup(_ raw: UnsafeMutableRawPointer?) -> NvRuntimeRouterTransport? {
        guard let raw else { return nil }
        let id = UInt(bitPattern: raw)
        return state.withLock { s in
            guard let box = s.hubs[id] else { return nil }
            guard let transport = box.transport else {
                s.hubs.removeValue(forKey: id)
                return nil
            }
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
    defer {
        if let rel = payload.release {
            rel(payload.release_ctx)
        }
    }
    _ = reqId
    guard let cb = _RouterAsyncRegistry.shared.take(ctx) else { return }
    if status == 0 {
        if payload.len > 0, let ptr = payload.ptr {
            cb(.success(Array(UnsafeBufferPointer(start: ptr, count: payload.len))))
        } else {
            cb(.success([]))
        }
    } else {
        cb(.failure(.status(_mapHostError(status))))
    }
}

private func _nvRouterOnEvent(
    _ ctx: UnsafeMutableRawPointer?,
    _ serviceId: NvHostServiceId,
    _ eventId: UInt32,
    _ flags: UInt32,
    _ payload: NvOwnedBuf
) {
    defer {
        if let rel = payload.release {
            rel(payload.release_ctx)
        }
    }
    guard let transport = _RouterEventHubRegistry.shared.lookup(ctx) else { return }
    let bytes: [UInt8]
    if payload.len > 0, let ptr = payload.ptr {
        bytes = Array(UnsafeBufferPointer(start: ptr, count: payload.len))
    } else {
        bytes = []
    }
    transport._deliverEvent(NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes))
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
public final class NvRuntimeRouterTransport: NvServiceTransport, @unchecked Sendable {
    private let api: UnsafePointer<NvRuntimeApi>
    private let handle: NvRuntimeHandle
    public let ownerTag: UInt64
    public let eventBufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy

    private struct EventState {
        var hubToken: UInt = 0
        var cbInstalled: Bool = false
        var syncInProgress: Bool = false
        var syncThread: ObjectIdentifier? = nil
        var hookGen: UInt64 = 0
        var shutdown: Bool = false
        var nextSubId: UInt64 = 0
        var subscribers: [UInt64: (UInt32, AsyncStream<NvRawHostEvent>.Continuation)] = [:]
        var retained: [UInt64: NvRawHostEvent] = [:]
    }

    private let cond = NSCondition()
    private var evState = EventState()
    private let verifiedSchemas = NvLockedState<[UInt32: UInt64]>([:])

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

    deinit {
        shutdown()
    }

    public func shutdown() {
        let subsToFinish: [AsyncStream<NvRawHostEvent>.Continuation]
        cond.lock()
        evState.shutdown = true
        subsToFinish = evState.subscribers.values.map { $0.1 }
        evState.subscribers.removeAll()
        evState.retained.removeAll()
        evState.hookGen &+= 1
        let me = ObjectIdentifier(Thread.current)
        while evState.syncInProgress && evState.syncThread != me {
            cond.wait()
        }
        cond.unlock()
        syncEventHook()
        for cont in subsToFinish {
            cont.finish()
        }
        if ownerTag != 0 {
            _ = api.pointee.cancel_host_request(handle, ownerTag, 0)
        }
    }

    private func syncEventHook() {
        let me = ObjectIdentifier(Thread.current)
        while true {
            cond.lock()
            if evState.syncInProgress {
                cond.unlock()
                return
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

    private func retryBufferTooSmall(
        serviceId: UInt32,
        methodId: UInt32,
        request: [UInt8],
        initialNeed: Int
    ) throws -> [UInt8] {
        var need = initialNeed
        for _ in 0..<_nvMaxBufferRetries {
            guard need > 0 else {
                throw DirectError.status(ModStatus.internalError.rawValue)
            }
            var heapBuf = [UInt8](repeating: 0, count: need)
            var retryLen: Int = 0
            let rc: Int32 = request.withUnsafeBufferPointer { reqPtr in
                let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                return heapBuf.withUnsafeMutableBufferPointer { outPtr in
                    api.pointee.invoke_host_service(
                        handle, ownerTag, serviceId, methodId, reqSlice,
                        outPtr.baseAddress, outPtr.count, &retryLen, nil, nil, nil
                    )
                }
            }
            if rc == 0 {
                if retryLen < heapBuf.count { heapBuf.removeLast(heapBuf.count - retryLen) }
                return heapBuf
            }
            if rc != _nvHostBufferTooSmall {
                throw DirectError.status(_mapHostError(rc))
            }
            need = retryLen
        }
        throw DirectError.status(ModStatus.internalError.rawValue)
    }

    public func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws {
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
            if let msg = diag {
                throw DirectError.remote(msg)
            }
            throw DirectError.status(ModStatus.schemaMismatch.rawValue)
        }
        if rc == _nvHostOk {
            verifiedSchemas.withLock { $0[serviceId] = schemaHash }
        }
    }

    public func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        var outLen: Int = 0
        var reply: [UInt8]? = nil
        var diag: String? = nil
        let rc: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: _nvStackScratchCap) { outPtr in
            let status: Int32 = request.withUnsafeBufferPointer { reqPtr in
                let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                return api.pointee.invoke_host_service(
                    handle, ownerTag, serviceId, methodId, reqSlice,
                    outPtr.baseAddress, outPtr.count, &outLen, nil, nil, nil
                )
            }
            if status == _nvHostOk {
                reply = outLen == 0 ? [] : Array(outPtr.prefix(outLen))
            } else if status == _nvHostSchemaMismatch && outLen > 0 {
                diag = String(decoding: outPtr.prefix(outLen), as: UTF8.self)
            }
            return status
        }
        if let bytes = reply {
            return bytes
        }
        if rc == _nvHostBufferTooSmall {
            return try retryBufferTooSmall(serviceId: serviceId, methodId: methodId, request: request, initialNeed: outLen)
        }
        if rc == _nvHostSchemaMismatch, let msg = diag {
            throw DirectError.remote(msg)
        }
        throw DirectError.status(_mapHostError(rc))
    }

    public func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        final class CancelBox: @unchecked Sendable {
            let state = NvLockedState<(reqId: UInt64, cancelled: Bool)>((0, false))
        }
        let cancelBox = CancelBox()

        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<[UInt8], Error>) in
                let ctx = _RouterAsyncRegistry.shared.insert { result in
                    switch result {
                    case .success(let bytes): cont.resume(returning: bytes)
                    case .failure(let err): cont.resume(throwing: err)
                    }
                }
                var outLen: Int = 0
                var reqId: UInt64 = 0
                var syncBytes: [UInt8]? = nil
                let rc: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: _nvStackScratchCap) { outPtr in
                    let status: Int32 = request.withUnsafeBufferPointer { reqPtr in
                        let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                        return self.api.pointee.invoke_host_service(
                            self.handle, self.ownerTag, serviceId, methodId, reqSlice,
                            outPtr.baseAddress, outPtr.count, &outLen, &reqId,
                            _nvRouterOnComplete, ctx
                        )
                    }
                    if status == 0 {
                        syncBytes = outLen == 0 ? [] : Array(outPtr.prefix(outLen))
                    }
                    return status
                }
                if rc == _nvHostPending {
                    let shouldCancelNow = cancelBox.state.withLock { s -> Bool in
                        s.reqId = reqId
                        return s.cancelled
                    }
                    if shouldCancelNow && reqId != 0 {
                        _ = self.api.pointee.cancel_host_request(self.handle, self.ownerTag, reqId)
                    }
                    return
                }
                guard let cb = _RouterAsyncRegistry.shared.take(ctx) else { return }
                if let bytes = syncBytes {
                    cb(.success(bytes))
                } else if rc == _nvHostBufferTooSmall {
                    do {
                        let bytes = try self.retryBufferTooSmall(
                            serviceId: serviceId, methodId: methodId, request: request, initialNeed: outLen
                        )
                        cb(.success(bytes))
                    } catch let err as DirectError {
                        cb(.failure(err))
                    } catch {
                        cb(.failure(.status(ModStatus.internalError.rawValue)))
                    }
                } else {
                    cb(.failure(.status(_mapHostError(rc))))
                }
            }
        } onCancel: {
            let idToCancel = cancelBox.state.withLock { s -> UInt64 in
                s.cancelled = true
                return s.reqId
            }
            if idToCancel != 0 {
                _ = self.api.pointee.cancel_host_request(self.handle, self.ownerTag, idToCancel)
            }
        }
    }

    public func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: eventBufferingPolicy) { continuation in
            cond.lock()
            if evState.shutdown {
                cond.unlock()
                continuation.finish()
                return
            }
            evState.nextSubId &+= 1
            let subId = evState.nextSubId
            let toReplay: [NvRawHostEvent]
            if evState.cbInstalled {
                toReplay = evState.retained.values.filter { $0.serviceId == serviceId }
            } else {
                toReplay = []
                evState.hookGen &+= 1
            }
            evState.subscribers[subId] = (serviceId, continuation)
            cond.unlock()

            syncEventHook()

            for ev in toReplay {
                continuation.yield(ev)
            }
            continuation.onTermination = { [weak self] _ in
                guard let self else { return }
                self.cond.lock()
                self.evState.subscribers.removeValue(forKey: subId)
                if self.evState.subscribers.isEmpty {
                    self.evState.retained.removeAll()
                    self.evState.hookGen &+= 1
                }
                self.cond.unlock()
                self.syncEventHook()
            }
        }
    }

    fileprivate func _deliverEvent(_ event: NvRawHostEvent) {
        cond.lock()
        if (event.flags & nvDirectEventFlagRetained) != 0 {
            let key = (UInt64(event.serviceId) << 32) | UInt64(event.eventId)
            evState.retained[key] = event
        }
        var targets: [AsyncStream<NvRawHostEvent>.Continuation] = []
        for (_, (svc, cont)) in evState.subscribers where svc == event.serviceId {
            targets.append(cont)
        }
        cond.unlock()
        for cont in targets {
            cont.yield(event)
        }
    }
}
