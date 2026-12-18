import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSplashApple
import XCTest

private final class MockSplashTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var currentState: SplashState = .visible
        var preventCalls: Int = 0
    }
    let state = NvLockedState(State())

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == SplashDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case SplashDirectConstants.methodPreventAutoHide:
            state.withLock { $0.preventCalls += 1 }
            return []
        case SplashDirectConstants.methodHide:
            var r = WireReader(request)
            let exit = try SplashExit.decodeWire(from: &r)
            try r.requireEnd()
            if exit.kind == .instant && exit.durationMs != 0 {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            state.withLock { $0.currentState = .hidden }
            return []
        case SplashDirectConstants.methodState:
            return [state.withLock { $0.currentState.rawValue }]
        case SplashDirectConstants.methodMetrics:
            let vis = state.withLock { $0.currentState != .hidden }
            let m = SplashMetrics(
                visible: vis,
                hasIconRect: true,
                iconX: 135,
                iconY: 362,
                iconWidth: 120,
                iconHeight: 120,
                viewportWidth: 390,
                viewportHeight: 844
            )
            var w = WireWriter()
            try m.encodeWire(into: &w)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class SplashClientTests: XCTestCase {
    func testInProcessAndDefaultRegistryClientWithAppleSplashHost() throws {
        let host = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))
        NvServiceRegistry.shared.registerProvider(host, for: SplashDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: SplashDirectConstants.serviceId) }

        let client = SplashClient()
        XCTAssertEqual(try client.state(), .visible)
        XCTAssertTrue(try client.metrics().visible)

        try client.preventAutoHide()
        host.notifyFirstFrame()
        XCTAssertEqual(try client.state(), .visible)

        XCTAssertThrowsError(try client.hide(SplashExit(kind: .instant, durationMs: 25, scaleX1000: 1000))) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        try client.hide(SplashExit(kind: .instant, durationMs: 0, scaleX1000: 1000))
        XCTAssertEqual(try client.state(), .hidden)
        XCTAssertFalse(try client.metrics().visible)
    }

    func testMockTransportClientRoundTripsAndErrors() throws {
        let mock = MockSplashTransport()
        let client = SplashClient(transport: mock)

        XCTAssertEqual(try client.state(), .visible)
        try client.preventAutoHide()
        XCTAssertEqual(mock.state.withLock { $0.preventCalls }, 1)

        let m = try client.metrics()
        XCTAssertTrue(m.visible)
        XCTAssertTrue(m.hasIconRect)
        XCTAssertEqual(m.viewportWidth, 390, accuracy: 0.5)

        XCTAssertThrowsError(try client.hide(SplashExit(kind: .instant, durationMs: 10, scaleX1000: 1000))) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        try client.hide(SplashExit(kind: .scaleFade, durationMs: 240, scaleX1000: 1080))
        XCTAssertEqual(try client.state(), .hidden)
        XCTAssertFalse(try client.metrics().visible)
    }

    func testLiveRuntimeRouterTransportRoundTripsAcrossLibNvRuntime() throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let host = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))
        let reg = SplashHostRegistration(host)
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
            guard serviceId == SplashDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = SplashHostRegistration.wireToDirect(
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
        let client = SplashClient(transport: router)

        XCTAssertEqual(try client.state(), .visible)
        try client.preventAutoHide()
        XCTAssertTrue(try client.metrics().visible)

        XCTAssertThrowsError(try client.hide(SplashExit(kind: .fade, durationMs: 9999, scaleX1000: 1000))) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        try client.hide(SplashExit(kind: .instant, durationMs: 0, scaleX1000: 1000))
        XCTAssertEqual(try client.state(), .hidden)
        XCTAssertFalse(try client.metrics().visible)
    }
}
