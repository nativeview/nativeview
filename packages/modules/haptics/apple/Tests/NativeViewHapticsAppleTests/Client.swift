import CNvAbi
import Darwin
import Foundation
import NativeViewHapticsApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class RecordingHapticsProvider: HapticsProvider, @unchecked Sendable {
    struct State {
        var log: [String] = []
        var failUnsupported: Bool = false
    }
    let state = NvLockedState(State())

    func impact(surface _: NvSurfaceToken, style: ImpactStyle) throws {
        try state.withLock { s in
            if s.failUnsupported { throw DirectError.status(ModStatus.unsupported.rawValue) }
            s.log.append("impact:\(style.rawValue)")
        }
    }

    func notification(surface _: NvSurfaceToken, kind: NotificationHaptic) throws {
        try state.withLock { s in
            if s.failUnsupported { throw DirectError.status(ModStatus.unsupported.rawValue) }
            s.log.append("notification:\(kind.rawValue)")
        }
    }

    func selection(surface _: NvSurfaceToken) throws {
        try state.withLock { s in
            if s.failUnsupported { throw DirectError.status(ModStatus.unsupported.rawValue) }
            s.log.append("selection")
        }
    }

    func interaction(surface _: NvSurfaceToken, kind: InteractionHaptic) throws {
        try state.withLock { s in
            if s.failUnsupported { throw DirectError.status(ModStatus.unsupported.rawValue) }
            s.log.append("interaction:\(kind.rawValue)")
        }
    }

    func prepare(surface _: NvSurfaceToken, style: HapticStyle) throws {
        try state.withLock { s in
            if s.failUnsupported { throw DirectError.status(ModStatus.unsupported.rawValue) }
            s.log.append("prepare:\(style.rawValue)")
        }
    }
}

private final class MockHapticsTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var log: [String] = []
        var failUnsupported: Bool = false
    }
    let state = NvLockedState(State())

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == HapticsDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return try state.withLock { s in
            if s.failUnsupported {
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
            var r = WireReader(request)
            switch methodId {
            case HapticsDirectConstants.methodImpact:
                let style = try ImpactStyle.decodeRaw(try r.readU8())
                try r.requireEnd()
                s.log.append("impact:\(style.rawValue)")
                return []
            case HapticsDirectConstants.methodNotification:
                let kind = try NotificationHaptic.decodeRaw(try r.readU8())
                try r.requireEnd()
                s.log.append("notification:\(kind.rawValue)")
                return []
            case HapticsDirectConstants.methodSelection:
                try r.requireEnd()
                s.log.append("selection")
                return []
            case HapticsDirectConstants.methodInteraction:
                let kind = try InteractionHaptic.decodeRaw(try r.readU8())
                try r.requireEnd()
                s.log.append("interaction:\(kind.rawValue)")
                return []
            case HapticsDirectConstants.methodPrepare:
                let style = try HapticStyle.decodeRaw(try r.readU8())
                try r.requireEnd()
                s.log.append("prepare:\(style.rawValue)")
                return []
            default:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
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

final class HapticsClientTests: XCTestCase {
    func testInProcessAndDefaultRegistryClientCallsProviderDirectly() throws {
        let provider = RecordingHapticsProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: HapticsDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: HapticsDirectConstants.serviceId) }

        let client = HapticsClient()
        try client.prepare(.impactHeavy)
        try client.impact(.heavy)
        try client.notification(.success)
        try client.selection()
        try client.interaction(.toggleOn)

        XCTAssertEqual(
            provider.state.withLock { $0.log },
            ["prepare:4", "impact:3", "notification:1", "selection", "interaction:1"]
        )

        provider.state.withLock { $0.failUnsupported = true }
        XCTAssertThrowsError(try client.impact(.light)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }

        // Also exercise the real AppleHapticsHost in-process (returns OK on Force Touch Macs or Unsupported).
        let appleClient = HapticsClient(provider: AppleHapticsHost())
        do {
            try appleClient.selection()
        } catch DirectError.status(let code) {
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }

    func testMockTransportClientRoundTripsAllMethodsAndErrors() throws {
        let transport = MockHapticsTransport()
        let client = HapticsClient(transport: transport)

        try client.prepare(.selection)
        try client.impact(.rigid)
        try client.notification(.warning)
        try client.selection()
        try client.interaction(.longPress)

        XCTAssertEqual(
            transport.state.withLock { $0.log },
            ["prepare:1", "impact:5", "notification:2", "selection", "interaction:3"]
        )

        transport.state.withLock { $0.failUnsupported = true }
        XCTAssertThrowsError(try client.selection()) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }

    func testLiveRuntimeRouterClientRoundTripsAcrossLibNvRuntime() throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = RecordingHapticsProvider()
        let reg = HapticsHostRegistration(provider)
        let rc = reg.register(
            with: rt.api.pointee.register_host_ops!,
            unregister: rt.api.pointee.unregister_host_ops
        )
        XCTAssertGreaterThanOrEqual(rc, 0)
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == HapticsDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 {
                    box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
                }
            }
            let st = HapticsHostRegistration.wireToDirect(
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
                reply.bytes.withUnsafeBytes { raw in
                    _ = memcpy(outBuf, raw.baseAddress!, reply.bytes.count)
                }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = HapticsClient(transport: router)

        try client.prepare(.impactMedium)
        try client.impact(.medium)
        try client.notification(.error)
        try client.selection()
        try client.interaction(.toggleOff)

        XCTAssertEqual(
            provider.state.withLock { $0.log },
            ["prepare:3", "impact:2", "notification:3", "selection", "interaction:2"]
        )

        provider.state.withLock { $0.failUnsupported = true }
        XCTAssertThrowsError(try client.impact(.soft)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }
}
