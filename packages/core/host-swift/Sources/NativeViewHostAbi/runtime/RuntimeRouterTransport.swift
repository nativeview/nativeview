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

    private struct State {
        var nextId: UInt = 1
        var hubs: [UInt: NvRuntimeRouterTransport] = [:]
    }

    private let state = NvLockedState(State())

    func register(_ transport: NvRuntimeRouterTransport) -> UInt {
        state.withLock { s in
            var id = s.nextId
            s.nextId &+= 1
            if id == 0 { id = 1; s.nextId = 2 }
            s.hubs[id] = transport
            return id
        }
    }

    func unregister(_ id: UInt) {
        _ = state.withLock { $0.hubs.removeValue(forKey: id) }
    }

    func lookup(_ raw: UnsafeMutableRawPointer?) -> NvRuntimeRouterTransport? {
        guard let raw else { return nil }
        return state.withLock { $0.hubs[UInt(bitPattern: raw)] }
    }
}

private func _nvRouterOnComplete(
    _ ctx: UnsafeMutableRawPointer?,
    _ reqId: NvHostRequestId,
    _ status: Int32,
    _ payload: NvBufferSlice
) {
    _ = reqId
    guard let cb = _RouterAsyncRegistry.shared.take(ctx) else { return }
    if status == 0 {
        if payload.len > 0, let ptr = payload.ptr {
            cb(.success(Array(UnsafeBufferPointer(start: ptr, count: payload.len))))
        } else {
            cb(.success([]))
        }
    } else {
        cb(.failure(.status(status < 0 ? status : ModStatus.internalError.rawValue)))
    }
}

private func _nvRouterOnEvent(
    _ ctx: UnsafeMutableRawPointer?,
    _ serviceId: NvHostServiceId,
    _ eventId: UInt32,
    _ flags: UInt32,
    _ payload: NvBufferSlice
) {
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

    private struct EventState {
        var hubToken: UInt = 0
        var nextSubId: UInt64 = 0
        var subscribers: [UInt64: (UInt32, AsyncStream<NvRawHostEvent>.Continuation)] = [:]
    }

    private let evState = NvLockedState(EventState())

    public init(api: UnsafePointer<NvRuntimeApi>, handle: NvRuntimeHandle, ownerTag: UInt64? = nil) {
        self.api = api
        self.handle = handle
        self.ownerTag = ownerTag ?? _allocSwiftOwnerTag()
    }

    deinit {
        shutdown()
    }

    public func shutdown() {
        let tokenToRemove: UInt = evState.withLock { s in
            for (_, (_, cont)) in s.subscribers {
                cont.finish()
            }
            s.subscribers.removeAll()
            let t = s.hubToken
            s.hubToken = 0
            return t
        }
        if tokenToRemove != 0 {
            _ = api.pointee.set_host_event_callback(handle, nil, nil)
            _RouterEventHubRegistry.shared.unregister(tokenToRemove)
        }
        if ownerTag != 0 {
            _ = api.pointee.cancel_host_request(handle, ownerTag, 0)
        }
    }

    public func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        var stackBuf = [UInt8](repeating: 0, count: 256)
        var outLen: Int = 0
        let rc: Int32 = request.withUnsafeBufferPointer { reqPtr in
            let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
            return stackBuf.withUnsafeMutableBufferPointer { outPtr in
                api.pointee.invoke_host_service(
                    handle, ownerTag, serviceId, methodId, reqSlice,
                    outPtr.baseAddress, outPtr.count, &outLen, nil, nil, nil
                )
            }
        }
        if rc == 0 {
            return Array(stackBuf.prefix(outLen))
        }
        if rc == -1 { // NV_HOST_BUFFER_TOO_SMALL
            var heapBuf = [UInt8](repeating: 0, count: outLen)
            var retryLen: Int = 0
            let rc2: Int32 = request.withUnsafeBufferPointer { reqPtr in
                let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                return heapBuf.withUnsafeMutableBufferPointer { outPtr in
                    api.pointee.invoke_host_service(
                        handle, ownerTag, serviceId, methodId, reqSlice,
                        outPtr.baseAddress, outPtr.count, &retryLen, nil, nil, nil
                    )
                }
            }
            if rc2 == 0 {
                return Array(heapBuf.prefix(retryLen))
            }
            throw DirectError.status(rc2 < 0 ? rc2 : ModStatus.internalError.rawValue)
        }
        throw DirectError.status(rc < 0 ? rc : ModStatus.internalError.rawValue)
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
                var stackBuf = [UInt8](repeating: 0, count: 256)
                var outLen: Int = 0
                var reqId: UInt64 = 0
                let rc: Int32 = request.withUnsafeBufferPointer { reqPtr in
                    let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                    return stackBuf.withUnsafeMutableBufferPointer { outPtr in
                        self.api.pointee.invoke_host_service(
                            self.handle, self.ownerTag, serviceId, methodId, reqSlice,
                            outPtr.baseAddress, outPtr.count, &outLen, &reqId,
                            _nvRouterOnComplete, ctx
                        )
                    }
                }
                if rc == 1 { // NV_HOST_PENDING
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
                if rc == 0 {
                    cb(.success(Array(stackBuf.prefix(outLen))))
                } else if rc == -1 {
                    var heapBuf = [UInt8](repeating: 0, count: outLen)
                    var retryLen: Int = 0
                    let rc2: Int32 = request.withUnsafeBufferPointer { reqPtr in
                        let reqSlice = NvBufferSlice(ptr: reqPtr.baseAddress, len: reqPtr.count)
                        return heapBuf.withUnsafeMutableBufferPointer { outPtr in
                            self.api.pointee.invoke_host_service(
                                self.handle, self.ownerTag, serviceId, methodId, reqSlice,
                                outPtr.baseAddress, outPtr.count, &retryLen, nil, nil, nil
                            )
                        }
                    }
                    if rc2 == 0 {
                        cb(.success(Array(heapBuf.prefix(retryLen))))
                    } else {
                        cb(.failure(.status(rc2 < 0 ? rc2 : ModStatus.internalError.rawValue)))
                    }
                } else {
                    cb(.failure(.status(rc < 0 ? rc : ModStatus.internalError.rawValue)))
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
        AsyncStream { continuation in
            let (subId, installToken) = evState.withLock { s -> (UInt64, UInt) in
                s.nextSubId &+= 1
                let id = s.nextSubId
                s.subscribers[id] = (serviceId, continuation)
                if s.hubToken == 0 {
                    s.hubToken = _RouterEventHubRegistry.shared.register(self)
                    return (id, s.hubToken)
                }
                return (id, 0)
            }
            if installToken != 0 {
                _ = api.pointee.set_host_event_callback(
                    handle, _nvRouterOnEvent, UnsafeMutableRawPointer(bitPattern: installToken)
                )
            }
            continuation.onTermination = { [weak self] _ in
                guard let self else { return }
                let clearToken = self.evState.withLock { s -> UInt in
                    s.subscribers.removeValue(forKey: subId)
                    if s.subscribers.isEmpty && s.hubToken != 0 {
                        let t = s.hubToken
                        s.hubToken = 0
                        return t
                    }
                    return 0
                }
                if clearToken != 0 {
                    _ = self.api.pointee.set_host_event_callback(self.handle, nil, nil)
                    _RouterEventHubRegistry.shared.unregister(clearToken)
                }
            }
        }
    }

    fileprivate func _deliverEvent(_ event: NvRawHostEvent) {
        let targets = evState.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            var out: [AsyncStream<NvRawHostEvent>.Continuation] = []
            for (_, (svc, cont)) in s.subscribers where svc == event.serviceId {
                out.append(cont)
            }
            return out
        }
        for cont in targets {
            cont.yield(event)
        }
    }
}
