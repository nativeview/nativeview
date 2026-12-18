import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSecureStoreApple
import XCTest

private final class MemorySecureStoreProvider: SecureStoreProvider, @unchecked Sendable {
    private struct Key: Hashable {
        let service: String
        let account: String
    }
    private let state = NvLockedState<[Key: [UInt8]]>([:])

    func get(surface _: NvSurfaceToken, service: String, account: String) throws -> [UInt8]? {
        try AppleSecureStoreHost.validateKey(service: service, account: account)
        return state.withLock { $0[Key(service: service, account: account)] }
    }

    func set(surface _: NvSurfaceToken, service: String, account: String, secret: [UInt8]) throws {
        try AppleSecureStoreHost.validateKey(service: service, account: account)
        state.withLock { $0[Key(service: service, account: account)] = secret }
    }

    func delete(surface _: NvSurfaceToken, service: String, account: String) throws -> Bool {
        try AppleSecureStoreHost.validateKey(service: service, account: account)
        return state.withLock { $0.removeValue(forKey: Key(service: service, account: account)) != nil }
    }
}

private final class MockSecureStoreTransport: NvServiceTransport, @unchecked Sendable {
    private let backing = MemorySecureStoreProvider()

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == SecureStoreDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        let svc = try r.readStr()
        let acct = try r.readStr()
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        switch methodId {
        case SecureStoreDirectConstants.methodGet:
            try r.requireEnd()
            guard let bytes = try backing.get(surface: token, service: svc, account: acct) else { return [0] }
            return [1] + bytes
        case SecureStoreDirectConstants.methodSet:
            let secret = try r.readBytes()
            try r.requireEnd()
            try backing.set(surface: token, service: svc, account: acct, secret: secret)
            return []
        case SecureStoreDirectConstants.methodDelete:
            try r.requireEnd()
            let removed = try backing.delete(surface: token, service: svc, account: acct)
            return [removed ? 1 : 0]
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

final class SecureStoreClientTests: XCTestCase {
    private func exercise(_ client: SecureStoreClient) throws {
        XCTAssertNil(try client.get(service: "com.example.app", account: "token"))
        let secret: [UInt8] = [0x00, 0x01, 0x7F, 0xFF, 0x42]
        try client.set(service: "com.example.app", account: "token", secret: secret)
        XCTAssertEqual(try client.get(service: "com.example.app", account: "token"), secret)

        try client.set(service: "com.example.app", account: "empty", secret: [])
        XCTAssertEqual(try client.get(service: "com.example.app", account: "empty"), [])

        XCTAssertThrowsError(try client.get(service: "", account: "token")) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertTrue(try client.delete(service: "com.example.app", account: "token"))
        XCTAssertFalse(try client.delete(service: "com.example.app", account: "token"))
        XCTAssertNil(try client.get(service: "com.example.app", account: "token"))
    }

    func testInProcessAndDefaultRegistryClient() throws {
        let provider = MemorySecureStoreProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: SecureStoreDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: SecureStoreDirectConstants.serviceId) }

        try exercise(SecureStoreClient())
    }

    func testMockTransportClientRoundTripsAndErrors() throws {
        try exercise(SecureStoreClient(transport: MockSecureStoreTransport()))
    }

    func testLiveRuntimeRouterClientRoundTripsAcrossLibNvRuntime() throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = MemorySecureStoreProvider()
        let reg = SecureStoreHostRegistration(provider)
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
            guard serviceId == SecureStoreDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = SecureStoreHostRegistration.wireToDirect(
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
        try exercise(SecureStoreClient(transport: router))
    }
}
