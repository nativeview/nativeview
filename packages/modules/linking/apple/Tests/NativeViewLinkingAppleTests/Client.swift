import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewLinkingApple
import XCTest

private final class StubLinkingProvider: LinkingProvider, @unchecked Sendable {
    struct State {
        var opened: [String] = []
        var pending: [String] = []
    }
    let state = NvLockedState(State())

    func openUrl(surface _: NvSurfaceToken, url: String) throws {
        if url.isEmpty || url.hasPrefix("javascript:") {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        state.withLock { $0.opened.append(url) }
    }

    func canOpenUrl(surface _: NvSurfaceToken, url: String) throws -> Bool {
        url.hasPrefix("https://") || url.hasPrefix("nvdemo://")
    }

    func takePendingUrl(surface _: NvSurfaceToken) throws -> String? {
        state.withLock { s in
            s.pending.isEmpty ? nil : s.pending.removeFirst()
        }
    }

    func isAppClip(surface _: NvSurfaceToken) throws -> Bool { false }

    func presentAppClipOverlay(surface _: NvSurfaceToken, position _: AppClipOverlayPosition) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func dismissAppClipOverlay(surface _: NvSurfaceToken) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
}

private final class MockLinkingTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var opened: [String] = []
        var pending: [String] = []
        var nextSubId: UInt64 = 0
        var subscribers: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
        var unsubscribeCount: Int = 0
    }

    let state = NvLockedState(State())
    let bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy

    init(bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded) {
        self.bufferingPolicy = bufferingPolicy
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == LinkingDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return try state.withLock { s in
            switch methodId {
            case LinkingDirectConstants.methodOpenUrl:
                let url = String(decoding: request, as: UTF8.self)
                if url.isEmpty || url.hasPrefix("javascript:") {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                s.opened.append(url)
                return []
            case LinkingDirectConstants.methodCanOpenUrl:
                let url = String(decoding: request, as: UTF8.self)
                var w = WireWriter()
                w.putBool(url.hasPrefix("https://") || url.hasPrefix("nvdemo://"))
                return w.bytes
            case LinkingDirectConstants.methodTakePendingUrl:
                guard !s.pending.isEmpty else { return [0] }
                let next = s.pending.removeFirst()
                return [1] + Array(next.utf8)
            case LinkingDirectConstants.methodIsAppClip:
                var w = WireWriter()
                w.putBool(false)
                return w.bytes
            case LinkingDirectConstants.methodPresentAppClipOverlay,
                 LinkingDirectConstants.methodDismissAppClipOverlay:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            default:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: bufferingPolicy) { cont in
            let subId = state.withLock { s -> UInt64 in
                s.nextSubId &+= 1
                let id = s.nextSubId
                if serviceId == LinkingDirectConstants.serviceId {
                    s.subscribers[id] = cont
                }
                return id
            }
            cont.onTermination = { [weak self] _ in
                guard let self else { return }
                self.state.withLock { s in
                    if s.subscribers.removeValue(forKey: subId) != nil {
                        s.unsubscribeCount += 1
                    }
                }
            }
        }
    }

    func emitRaw(eventId: UInt32, payload: [UInt8] = []) {
        let ev = NvRawHostEvent(
            serviceId: LinkingDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: payload
        )
        let targets = state.withLock { Array($0.subscribers.values) }
        for cont in targets { cont.yield(ev) }
    }

    func enqueueAndWake(_ url: String) {
        state.withLock { $0.pending.append(url) }
        emitRaw(eventId: LinkingDirectConstants.eventUrlReceived, payload: [])
    }

    func finishAll() {
        let targets = state.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let all = Array(s.subscribers.values)
            s.subscribers.removeAll()
            return all
        }
        for cont in targets { cont.finish() }
    }

    var activeSubscribers: Int { state.withLock { $0.subscribers.count } }
}

final class LinkingClientTests: XCTestCase {
    func testInProcessAndDefaultRegistryClient() throws {
        let provider = StubLinkingProvider()
        provider.state.withLock { $0.pending.append("nvdemo://boot/1") }
        NvServiceRegistry.shared.registerProvider(provider, for: LinkingDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: LinkingDirectConstants.serviceId) }

        let client = LinkingClient()
        XCTAssertTrue(try client.canOpenUrl("https://nativeview.dev"))
        XCTAssertFalse(try client.canOpenUrl("unknown://x"))
        try client.openUrl("https://nativeview.dev/docs")
        XCTAssertEqual(provider.state.withLock { $0.opened }, ["https://nativeview.dev/docs"])
        XCTAssertEqual(try client.takePendingUrl(), "nvdemo://boot/1")
        XCTAssertNil(try client.takePendingUrl())
        XCTAssertFalse(try client.isAppClip())

        XCTAssertThrowsError(try client.presentAppClipOverlay(.bottom)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }

    func testMockTransportFanoutUnsubscribeBufferingAndMalformedResilience() async throws {
        let tx = MockLinkingTransport()
        let client = LinkingClient(transport: tx)

        XCTAssertTrue(try client.canOpenUrl("https://nativeview.dev"))
        try client.openUrl("https://nativeview.dev")

        let taskA = Task<Int, Error> {
            var count = 0
            for try await _ in client.urlReceived {
                count += 1
                if count == 1 { break }
            }
            return count
        }
        let taskB = Task<Int, Error> {
            var count = 0
            for try await _ in client.urlReceived {
                count += 1
                if count == 2 { break }
            }
            return count
        }

        for _ in 0..<20 where tx.activeSubscribers < 2 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 2)

        // Malformed non-empty payload must be dropped without breaking valid wakes.
        tx.emitRaw(eventId: LinkingDirectConstants.eventUrlReceived, payload: [0xFF])
        tx.enqueueAndWake("nvdemo://a")
        tx.enqueueAndWake("nvdemo://b")

        let countA = try await taskA.value
        let countB = try await taskB.value
        XCTAssertEqual(countA, 1)
        XCTAssertEqual(countB, 2)
        XCTAssertEqual(try client.takePendingUrl(), "nvdemo://a")
        XCTAssertEqual(try client.takePendingUrl(), "nvdemo://b")

        for _ in 0..<20 where tx.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 0)
        XCTAssertEqual(tx.state.withLock { $0.unsubscribeCount }, 2)

        // Bounded bufferingPolicy(.bufferingNewest(2)) drops older wakes during a burst.
        let boundedTx = MockLinkingTransport(bufferingPolicy: .bufferingNewest(2))
        let raw = boundedTx.events(serviceId: LinkingDirectConstants.serviceId)
        for _ in 0..<5 { boundedTx.emitRaw(eventId: LinkingDirectConstants.eventUrlReceived) }
        boundedTx.finishAll()
        var buffered = 0
        for await _ in raw { buffered += 1 }
        XCTAssertEqual(buffered, 2)

        // Task cancellation unsubscribes cleanly.
        let tx2 = MockLinkingTransport()
        let client2 = LinkingClient(transport: tx2)
        let stream = client2.urlReceived
        XCTAssertEqual(tx2.activeSubscribers, 1)
        let idle = Task { for try await _ in stream {} }
        try await Task.sleep(nanoseconds: 10_000_000)
        idle.cancel()
        _ = await idle.result
        for _ in 0..<20 where tx2.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx2.activeSubscribers, 0)
    }

    func testLiveRuntimeRouterTransportEventsAndStress() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = StubLinkingProvider()
        provider.state.withLock { $0.pending.append("nvdemo://live/swift") }
        let reg = LinkingHostRegistration(provider)
        XCTAssertGreaterThanOrEqual(
            reg.register(with: rt.api.pointee.register_host_ops!, unregister: rt.api.pointee.unregister_host_ops),
            0
        )
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == LinkingDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = LinkingHostRegistration.wireToDirect(
                ctx,
                NvSurfaceToken(surface_id: 0, reload_gen: 0),
                requestId,
                methodId,
                req.ptr,
                req.len,
                done,
                Unmanaged.passUnretained(reply).toOpaque()
            )
            if st < 0 { return st }
            if reply.status < 0 { return reply.status }
            outLen?.pointee = reply.bytes.count
            if reply.bytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { raw in _ = memcpy(outBuf, raw.baseAddress!, reply.bytes.count) }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = LinkingClient(transport: router)

        XCTAssertTrue(try client.canOpenUrl("https://nativeview.dev"))
        try client.openUrl("https://nativeview.dev/swift")
        XCTAssertEqual(try client.takePendingUrl(), "nvdemo://live/swift")

        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        XCTAssertNotNil(sink.emit_fn)

        let s1 = client.urlReceived
        let s2 = client.urlReceived
        let t1 = Task<Int, Error> {
            var n = 0
            for try await _ in s1 { n += 1; if n == 2 { break } }
            return n
        }
        let t2 = Task<Int, Error> {
            var n = 0
            for try await _ in s2 { n += 1; if n == 2 { break } }
            return n
        }

        XCTAssertGreaterThanOrEqual(
            LinkingHostRegistration.emitUrlReceived(sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0)),
            0
        )
        let slice = NvBufferSlice(ptr: nil, len: 0)
        XCTAssertEqual(
            rt.api.pointee.push_host_event(handle, LinkingDirectConstants.serviceId, LinkingDirectConstants.eventUrlReceived, slice),
            0
        )

        let r1 = try await t1.value
        let r2 = try await t2.value
        XCTAssertEqual(r1, 2)
        XCTAssertEqual(r2, 2)

        // Concurrent subscribe/cancel + emit stress loop.
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<4 {
                group.addTask {
                    for _ in 0..<40 {
                        let s = client.urlReceived
                        let reader = Task { for try await _ in s { break } }
                        await Task.yield()
                        reader.cancel()
                        _ = await reader.result
                    }
                }
            }
            let emitFn = rt.api.pointee.direct_event_emit
            group.addTask {
                let taskSink = NvDirectEventSink(sink_ctx: nil, emit_fn: emitFn)
                for _ in 0..<60 {
                    _ = LinkingHostRegistration.emitUrlReceived(sink: taskSink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0))
                    await Task.yield()
                }
            }
        }
    }
}
