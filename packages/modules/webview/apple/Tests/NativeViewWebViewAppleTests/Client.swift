import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWebViewApple
import XCTest

private final class StubWebViewProvider: WebViewProvider, @unchecked Sendable {
    struct State {
        var nextId: UInt32 = 1
        var urls: [UInt32: String] = [:]
        var cancelled: [UInt64] = []
        var deferEval = false
        var deferredEval: (@Sendable (Result<String, DirectError>) -> Void)?
    }

    let state = NvLockedState(State())

    func capabilities(surface _: NvSurfaceToken) throws -> WebViewCapabilities {
        WebViewCapabilities(supported: true, supportsEvaluateScript: true, supportsPostMessage: true, supportsHistoryQuery: true, supportsLoadHtml: true)
    }

    func createSession(surface _: NvSurfaceToken, config: WebViewConfig) throws -> UInt32 {
        if config.initialUrl.hasPrefix("javascript:") {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        return state.withLock { s in
            let id = s.nextId; s.nextId += 1
            s.urls[id] = config.initialUrl.isEmpty ? "about:blank" : config.initialUrl
            return id
        }
    }

    func closeSession(surface _: NvSurfaceToken, sessionId: UInt32) throws {
        try state.withLock { s in
            guard s.urls.removeValue(forKey: sessionId) != nil else { throw DirectError.status(ModStatus.notFound.rawValue) }
        }
    }

    func navigate(surface _: NvSurfaceToken, sessionId: UInt32, url: String) throws {
        if url.hasPrefix("javascript:") { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        try state.withLock { s in
            guard s.urls[sessionId] != nil else { throw DirectError.status(ModStatus.notFound.rawValue) }
            s.urls[sessionId] = url
        }
    }

    func loadHtml(surface _: NvSurfaceToken, sessionId: UInt32, html _: String, baseUrl: String?) throws {
        try state.withLock { s in
            guard s.urls[sessionId] != nil else { throw DirectError.status(ModStatus.notFound.rawValue) }
            s.urls[sessionId] = baseUrl ?? "about:blank"
        }
    }

    func reload(surface _: NvSurfaceToken, sessionId: UInt32) throws {}
    func stopLoading(surface _: NvSurfaceToken, sessionId: UInt32) throws {}
    func goBack(surface _: NvSurfaceToken, sessionId: UInt32) throws {}
    func goForward(surface _: NvSurfaceToken, sessionId: UInt32) throws {}
    func setAllowsBackForward(surface _: NvSurfaceToken, sessionId: UInt32, enabled _: Bool) throws {}

    func navigationState(surface _: NvSurfaceToken, sessionId _: UInt32) throws -> WebViewNavigationState {
        WebViewNavigationState(progressBps: 10_000, canGoBack: false, canGoForward: false, isLoading: false, attached: true)
    }

    func currentUrl(surface _: NvSurfaceToken, sessionId: UInt32) throws -> String {
        try state.withLock { s in
            guard let u = s.urls[sessionId] else { throw DirectError.status(ModStatus.notFound.rawValue) }
            return u
        }
    }

    func postMessage(surface _: NvSurfaceToken, sessionId _: UInt32, message _: String) throws {}

    func evaluateScript(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        sessionId _: UInt32,
        script: String,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        let deferred = state.withLock { s -> Bool in
            if s.deferEval { s.deferredEval = completion; return true }
            return false
        }
        if !deferred { completion(.success("eval:\(script)")) }
    }

    func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        let cb = state.withLock { s -> (@Sendable (Result<String, DirectError>) -> Void)? in
            s.cancelled.append(requestId)
            let c = s.deferredEval; s.deferredEval = nil; return c
        }
        cb?(.failure(.status(ModStatus.cancelled.rawValue)))
    }
}

private final class MemoryWebViewTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var nextSubId: UInt64 = 0
        var subs: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
        var unsubCount = 0
    }

    let provider = StubWebViewProvider()
    let state = NvLockedState(State())
    let bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy
    let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    init(bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded) {
        self.bufferingPolicy = bufferingPolicy
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == WebViewDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        var w = WireWriter()
        switch methodId {
        case WebViewDirectConstants.methodCapabilities:
            try provider.capabilities(surface: surface).encodeWire(into: &w)
        case WebViewDirectConstants.methodCreateSession:
            w.putU32(try provider.createSession(surface: surface, config: try WebViewConfig.decodeWire(from: &r)))
        case WebViewDirectConstants.methodCloseSession:
            try provider.closeSession(surface: surface, sessionId: try r.readU32())
        case WebViewDirectConstants.methodNavigate:
            try provider.navigate(surface: surface, sessionId: try r.readU32(), url: try r.readStr())
        case WebViewDirectConstants.methodCurrentUrl:
            return Array(try provider.currentUrl(surface: surface, sessionId: try r.readU32()).utf8)
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return w.bytes
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        if methodId == WebViewDirectConstants.methodEvaluateScript {
            var r = WireReader(request)
            _ = try r.readU32()
            let script = try r.readStr()
            return Array("eval:\(script)".utf8)
        }
        return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: bufferingPolicy) { cont in
            let id = state.withLock { s -> UInt64 in
                s.nextSubId &+= 1; s.subs[s.nextSubId] = cont; return s.nextSubId
            }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { s in
                    if s.subs.removeValue(forKey: id) != nil { s.unsubCount += 1 }
                }
            }
        }
    }

    func emitRaw(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(serviceId: WebViewDirectConstants.serviceId, eventId: eventId, flags: 0, payload: payload)
        for c in state.withLock({ Array($0.subs.values) }) { c.yield(ev) }
    }

    func emitLoadEnd(sessionId: UInt32, url: String) throws {
        var w = WireWriter()
        try WebViewLoadEndEvent(sessionId: sessionId, url: url, canGoBack: true, canGoForward: false).encodeWire(into: &w)
        emitRaw(eventId: WebViewDirectConstants.eventLoadEnd, payload: w.bytes)
    }

    func emitMessage(sessionId: UInt32, body: String) throws {
        var w = WireWriter()
        try WebViewMessageEvent(sessionId: sessionId, body: body).encodeWire(into: &w)
        emitRaw(eventId: WebViewDirectConstants.eventMessage, payload: w.bytes)
    }

    func finishAll() {
        let targets = state.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let all = Array(s.subs.values); s.subs.removeAll(); return all
        }
        for c in targets { c.finish() }
    }

    var activeSubscribers: Int { state.withLock { $0.subs.count } }
}

final class WebViewClientTests: XCTestCase {
    func testAppleHostDefaultRegistryAndAsyncCancel() async throws {
        let appleHost = AppleWebViewHost(isolated: true)
        let appleClient = WebViewClient(provider: appleHost)
        XCTAssertTrue(try appleClient.capabilities().supported)

        let stub = StubWebViewProvider()
        NvServiceRegistry.shared.registerProvider(stub, for: WebViewDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: WebViewDirectConstants.serviceId) }

        let client = WebViewClient()
        let sid = try client.createSession(WebViewConfig(initialUrl: "https://example.com/"))
        try client.navigate(sessionId: sid, url: "https://example.com/page")
        XCTAssertEqual(try client.currentUrl(sid), "https://example.com/page")
        let eval1 = try await client.evaluateScript(sessionId: sid, script: "2+2")
        XCTAssertEqual(eval1, "eval:2+2")

        // Task cancellation routes to provider.cancel
        stub.state.withLock { $0.deferEval = true }
        let task = Task { try await client.evaluateScript(sessionId: sid, script: "slow()") }
        try await Task.sleep(nanoseconds: 15_000_000)
        task.cancel()
        do {
            _ = try await task.value
            XCTFail("expected cancelled error")
        } catch {
            XCTAssertFalse(stub.state.withLock { $0.cancelled.isEmpty })
        }
        stub.state.withLock { $0.deferEval = false }
        try client.closeSession(sid)
    }

    func testEventsFanOutBufferingUnsubscribeAndMalformedResilience() async throws {
        let tx = MemoryWebViewTransport()
        let client = WebViewClient(transport: tx)
        let sid = try client.createSession(WebViewConfig(initialUrl: "https://example.com/"))
        let evalOk = try await client.evaluateScript(sessionId: sid, script: "ok")
        XCTAssertEqual(evalOk, "eval:ok")

        let taskA = Task<[String], Error> {
            var out: [String] = []
            for try await ev in client.loadEnd { out.append(ev.url); if out.count == 1 { break } }
            return out
        }
        let taskB = Task<[String], Error> {
            var out: [String] = []
            for try await ev in client.loadEnd { out.append(ev.url); if out.count == 2 { break } }
            return out
        }
        let taskMsg = Task<[String], Error> {
            var out: [String] = []
            for try await ev in client.message { out.append(ev.body); if out.count == 1 { break } }
            return out
        }

        for _ in 0..<20 where tx.activeSubscribers < 3 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 3)

        tx.emitRaw(eventId: WebViewDirectConstants.eventLoadEnd, payload: [0xFF])
        try tx.emitLoadEnd(sessionId: sid, url: "https://example.com/1")
        try tx.emitMessage(sessionId: sid, body: "hello")
        try tx.emitLoadEnd(sessionId: sid, url: "https://example.com/2")

        let gotA = try await taskA.value
        let gotB = try await taskB.value
        let gotMsg = try await taskMsg.value
        XCTAssertEqual(gotA, ["https://example.com/1"])
        XCTAssertEqual(gotB, ["https://example.com/1", "https://example.com/2"])
        XCTAssertEqual(gotMsg, ["hello"])

        for _ in 0..<20 where tx.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 0)

        let bounded = MemoryWebViewTransport(bufferingPolicy: .bufferingNewest(2))
        let raw = bounded.events(serviceId: WebViewDirectConstants.serviceId)
        for i in 1...5 { try bounded.emitMessage(sessionId: sid, body: "m\(i)") }
        bounded.finishAll()
        var bodies: [String] = []
        for await ev in raw where ev.eventId == WebViewDirectConstants.eventMessage {
            var r = WireReader(ev.payload)
            bodies.append(try WebViewMessageEvent.decodeWire(from: &r).body)
        }
        XCTAssertEqual(bodies, ["m4", "m5"])
        try client.closeSession(sid)
    }

    func testLiveRuntimeRouterTransport() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let stub = StubWebViewProvider()
        let reg = WebViewHostRegistration(stub)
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
            guard serviceId == WebViewDirectConstants.serviceId else { return -2 }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = WebViewHostRegistration.wireToDirect(
                ctx,
                NvSurfaceToken(surface_id: 1, reload_gen: 1),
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
            if reply.bytes.count > outCap { return -1 }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { _ = memcpy(outBuf, $0.baseAddress!, reply.bytes.count) }
            }
            return 0
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = WebViewClient(transport: router)

        let sid = try client.createSession(WebViewConfig(initialUrl: "https://example.com/"))
        XCTAssertEqual(try client.currentUrl(sid), "https://example.com/")

        let stream = client.loadEnd
        let reader = Task<String?, Error> {
            for try await ev in stream { return ev.url }
            return nil
        }
        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        XCTAssertGreaterThanOrEqual(
            WebViewHostRegistration.emitLoadEnd(
                sink: sink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                sessionId: sid,
                url: "https://example.com/done",
                canGoBack: true,
                canGoForward: false
            ),
            0
        )
        let gotUrl = try await reader.value
        XCTAssertEqual(gotUrl, "https://example.com/done")
        try client.closeSession(sid)
    }
}
