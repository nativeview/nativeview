import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewShareApple
import XCTest

private final class StubShareProvider: ShareProvider, @unchecked Sendable {
    struct State {
        var canShare: Bool = true
        var shared: [SharePayload] = []
        var cancelledIds: [UInt64] = []
    }
    let state = NvLockedState(State())

    func canShare(surface _: NvSurfaceToken) throws -> Bool {
        state.withLock { $0.canShare }
    }

    func share(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        payload: SharePayload,
        completion: @escaping @Sendable (Result<ShareResult, DirectError>) -> Void
    ) {
        let ok = state.withLock { s -> Bool in
            guard s.canShare else { return false }
            s.shared.append(payload)
            return true
        }
        if !ok {
            completion(.failure(.status(ModStatus.unsupported.rawValue)))
            return
        }
        if payload.text == nil && payload.url == nil && payload.filePaths.isEmpty {
            completion(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }
        completion(.success(ShareResult(outcome: .completed, activityType: "swift.test.share")))
    }

    func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        state.withLock { $0.cancelledIds.append(requestId) }
    }
}

private final class MockShareTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var shared: [SharePayload] = []
    }
    let state = NvLockedState(State())

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == ShareDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case ShareDirectConstants.methodCanShare:
            var w = WireWriter()
            w.putBool(true)
            return w.bytes
        case ShareDirectConstants.methodShare:
            var r = WireReader(request)
            let payload = try SharePayload.decodeWire(from: &r)
            try r.requireEnd()
            if payload.text == nil && payload.url == nil && payload.filePaths.isEmpty {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            state.withLock { $0.shared.append(payload) }
            var w = WireWriter()
            try ShareResult(outcome: .dismissed, activityType: nil).encodeWire(into: &w)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try Task.checkCancellation()
        return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class ShareClientTests: XCTestCase {
    func testInProcessAndDefaultRegistryClientHandlesAsyncAndPreCancellation() async throws {
        let provider = StubShareProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: ShareDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: ShareDirectConstants.serviceId) }

        let client = ShareClient()
        XCTAssertTrue(try client.canShare())

        let payload = SharePayload(
            title: "NativeView",
            text: "Hello from Swift",
            url: "https://nativeview.dev",
            filePaths: [],
            subject: "Docs"
        )
        let res = try await client.share(payload)
        XCTAssertEqual(res.outcome, .completed)
        XCTAssertEqual(res.activityType, "swift.test.share")

        // Pre-cancelled Task must throw Cancelled without invoking provider.
        let preCancelled = Task { () -> Bool in
            withUnsafeCurrentTask { $0?.cancel() }
            do {
                _ = try await client.share(payload)
                return false
            } catch DirectError.status(let code) {
                return code == ModStatus.cancelled.rawValue
            } catch {
                return false
            }
        }
        let sawCancelled = await preCancelled.value
        XCTAssertTrue(sawCancelled)
        XCTAssertEqual(provider.state.withLock { $0.shared.count }, 1)
    }

    func testMockTransportClientRoundTripsPayloadsAndErrors() async throws {
        let tx = MockShareTransport()
        let client = ShareClient(transport: tx)

        XCTAssertTrue(try client.canShare())
        let res = try await client.share(SharePayload(
            title: "Share",
            text: nil,
            url: "https://nativeview.dev/share",
            filePaths: ["/tmp/notes.txt"],
            subject: nil
        ))
        XCTAssertEqual(res.outcome, .dismissed)
        XCTAssertNil(res.activityType)

        do {
            _ = try await client.share(SharePayload(title: nil, text: nil, url: nil, filePaths: [], subject: nil))
            XCTFail("Expected invalidArg")
        } catch DirectError.status(let code) {
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
    }

    func testLiveRuntimeRouterClientRoundTripsAcrossLibNvRuntime() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = StubShareProvider()
        let reg = ShareHostRegistration(provider)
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
            guard serviceId == ShareDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = ShareHostRegistration.wireToDirect(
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
        let client = ShareClient(transport: router)

        XCTAssertTrue(try client.canShare())
        let res = try await client.share(SharePayload(
            title: "Live Swift",
            text: "Hello live router",
            url: "https://nativeview.dev",
            filePaths: [],
            subject: nil
        ))
        XCTAssertEqual(res.outcome, .completed)
        XCTAssertEqual(res.activityType, "swift.test.share")
    }
}
