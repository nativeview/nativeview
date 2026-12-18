import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWebAuthApple
import XCTest

private final class MemoryWebAuthProvider: WebAuthProvider, @unchecked Sendable {
    private struct State {
        var deferred = false
        var pendingId: UInt64?
        var pendingDone: (@Sendable (Result<WebAuthResult, DirectError>) -> Void)?
    }

    private let state = NvLockedState<State>(State())

    func setDeferred(_ value: Bool) {
        state.withLock { $0.deferred = value }
    }

    func canAuthenticate(surface _: NvSurfaceToken) throws -> Bool { true }

    func authenticate(
        surface _: NvSurfaceToken,
        requestId: UInt64,
        request: WebAuthRequest,
        completion onDone: @escaping @Sendable (Result<WebAuthResult, DirectError>) -> Void
    ) {
        guard request.url.hasPrefix("https://"), !request.callbackScheme.isEmpty else {
            onDone(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }
        let isDeferred = state.withLock { s -> Bool in
            if s.deferred {
                s.pendingId = requestId
                s.pendingDone = onDone
                return true
            }
            return false
        }
        if isDeferred { return }
        onDone(.success(WebAuthResult(
            outcome: .completed,
            callbackUrl: "\(request.callbackScheme)://callback?code=swift-code&state=s1"
        )))
    }

    func cancelSession(surface _: NvSurfaceToken) throws {
        let cb = state.withLock { s -> (@Sendable (Result<WebAuthResult, DirectError>) -> Void)? in
            s.pendingId = nil
            let done = s.pendingDone
            s.pendingDone = nil
            return done
        }
        cb?(.success(WebAuthResult(outcome: .cancelled, callbackUrl: nil)))
    }

    func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        let cb = state.withLock { s -> (@Sendable (Result<WebAuthResult, DirectError>) -> Void)? in
            guard s.pendingId == requestId else { return nil }
            s.pendingId = nil
            let done = s.pendingDone
            s.pendingDone = nil
            return done
        }
        cb?(.failure(.status(ModStatus.cancelled.rawValue)))
    }
}

private final class MockWebAuthTransport: NvServiceTransport, @unchecked Sendable {
    private let provider: MemoryWebAuthProvider
    private let nextId = NvLockedState<UInt64>(1)

    init(provider: MemoryWebAuthProvider) {
        self.provider = provider
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request _: [UInt8]) throws -> [UInt8] {
        guard serviceId == WebAuthDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        switch methodId {
        case WebAuthDirectConstants.methodCanAuthenticate:
            var w = WireWriter()
            w.putBool(try provider.canAuthenticate(surface: token))
            return w.bytes
        case WebAuthDirectConstants.methodCancelSession:
            try provider.cancelSession(surface: token)
            return []
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        guard serviceId == WebAuthDirectConstants.serviceId,
              methodId == WebAuthDirectConstants.methodAuthenticate else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        let req = try WebAuthRequest.decodeWire(from: &r)
        try r.requireEnd()
        let reqId = nextId.withLock { v -> UInt64 in let cur = v; v += 1; return cur }
        let res: WebAuthResult = try await withCheckedThrowingContinuation { cont in
            provider.authenticate(surface: NvSurfaceToken(surface_id: 0, reload_gen: 0), requestId: reqId, request: req) { result in
                cont.resume(with: result)
            }
        }
        var w = WireWriter()
        try res.encodeWire(into: &w)
        return w.bytes
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class WebAuthClientTests: XCTestCase {
    private func exercise(_ client: WebAuthClient, provider: MemoryWebAuthProvider) async throws {
        XCTAssertTrue(try client.canAuthenticate())

        let req = WebAuthRequest(
            url: "https://idp.example.com/authorize?state=s1",
            callbackScheme: "nvauth",
            ephemeralSession: true
        )
        let res = try await client.authenticate(req)
        XCTAssertEqual(res.outcome, .completed)
        XCTAssertEqual(res.callbackUrl, "nvauth://callback?code=swift-code&state=s1")

        do {
            _ = try await client.authenticate(WebAuthRequest(
                url: "javascript:alert(1)",
                callbackScheme: "nvauth",
                ephemeralSession: false
            ))
            XCTFail("expected invalidArg")
        } catch let err as DirectError {
            XCTAssertEqual(err, .status(ModStatus.invalidArg.rawValue))
        }

        provider.setDeferred(true)
        defer { provider.setDeferred(false) }
        let pending = Task { try await client.authenticate(req) }
        try await Task.sleep(for: .milliseconds(15))
        try client.cancelSession()
        let cancelled = try await pending.value
        XCTAssertEqual(cancelled.outcome, .cancelled)
        XCTAssertNil(cancelled.callbackUrl)
    }

    func testInProcessAndDefaultRegistryClient() async throws {
        let provider = MemoryWebAuthProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: WebAuthDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: WebAuthDirectConstants.serviceId) }

        try await exercise(WebAuthClient(), provider: provider)
    }

    func testMockTransportClientRoundTripsAndCancels() async throws {
        let provider = MemoryWebAuthProvider()
        try await exercise(WebAuthClient(transport: MockWebAuthTransport(provider: provider)), provider: provider)
    }

    func testLiveRuntimeRouterClientRoundTripsAcrossLibNvRuntime() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = MemoryWebAuthProvider()
        let reg = WebAuthHostRegistration(provider)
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
            guard serviceId == WebAuthDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = WebAuthHostRegistration.wireToDirect(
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
        let client = WebAuthClient(transport: router)
        XCTAssertTrue(try client.canAuthenticate())
        let res = try await client.authenticate(WebAuthRequest(
            url: "https://idp.example.com/authorize?state=s1",
            callbackScheme: "nvauth",
            ephemeralSession: true
        ))
        XCTAssertEqual(res.outcome, .completed)
        XCTAssertEqual(res.callbackUrl, "nvauth://callback?code=swift-code&state=s1")
    }
}
