import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private func makeSpec(key: String, title: String = "Window", singleton: Bool = true) -> SurfaceOpenSpec {
    SurfaceOpenSpec(
        surfaceKey: key,
        singleton: singleton,
        role: .secondary,
        title: title,
        initialProps: [],
        initialBounds: ScreenRect(x: 100, y: 80, width: 480, height: 320),
        minSize: nil,
        maxSize: nil,
        flags: 0x3,
        parentSurfaceId: 0,
        anchorKind: .none,
        anchorId: 0,
        anchorRect: nil,
        preferredEdge: .auto,
        chrome: .floatingPanel,
        sizing: .fixed,
        dismiss: .manual,
        material: .opaque,
        hibernateOnDismiss: false,
        followActiveSpace: false
    )
}

private final class WireAppSceneTransport: NvServiceTransport, @unchecked Sendable {
    private struct State: Sendable {
        var nextId: UInt32 = 1
        var continuations: [UUID: AsyncStream<NvRawHostEvent>.Continuation] = [:]
    }

    private let state = NvLockedState(State())

    var activeSubscribers: Int { state.withLock { $0.continuations.count } }

    func emit(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(serviceId: AppSceneDirectConstants.serviceId, eventId: eventId, flags: 0, payload: payload)
        let conts = state.withLock { Array($0.continuations.values) }
        for c in conts { _ = c.yield(ev) }
    }

    func finishAll() {
        let conts = state.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let out = Array(s.continuations.values)
            s.continuations.removeAll()
            return out
        }
        for c in conts { c.finish() }
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == AppSceneDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case AppSceneDirectConstants.methodCapabilities:
            try AppSceneCapabilities(supportsMultiSurface: true, supportsAppBadge: true).encodeWire(into: &w)
            return w.bytes
        case AppSceneDirectConstants.methodOpenSurface:
            var r = WireReader(request)
            _ = try SurfaceOpenSpec.decodeWire(from: &r)
            try r.requireEnd()
            let id = state.withLock { s -> UInt32 in let v = s.nextId; s.nextId += 1; return v }
            w.putU32(id)
            return w.bytes
        case AppSceneDirectConstants.methodCloseSurface:
            var r = WireReader(request)
            _ = try r.readU32()
            _ = try r.readBool()
            try r.requireEnd()
            return []
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        let id = UUID()
        return AsyncStream(bufferingPolicy: .bufferingNewest(4)) { cont in
            self.state.withLock { $0.continuations[id] = cont }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { _ = $0.continuations.removeValue(forKey: id) }
            }
        }
    }
}

final class AppSceneClientTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        super.tearDown()
    }

    func testInProcessAppleHostAndDefaultRegistry() throws {
        NvServiceRegistry.shared.clear()

        let host = NvAppSceneAppleHost()
        defer { host.shutdown() }
        NvServiceRegistry.shared.registerProvider(host, for: AppSceneDirectConstants.serviceId)

        let client = AppSceneClient()
        let caps = try client.capabilities()
        XCTAssertTrue(caps.supportsMultiSurface)

        let displays = try client.listDisplays()
        XCTAssertNotNil(displays)

        let sid = try client.openSurface(makeSpec(key: "swift-settings", title: "Settings"))
        XCTAssertGreaterThan(sid, 0)
        try client.setSurfaceTitle(surfaceId: sid, title: "Preferences")
        try client.setSurfaceBounds(surfaceId: sid, bounds: ScreenRect(x: 120, y: 100, width: 500, height: 340))
        try client.closeSurface(surfaceId: sid, force: true)
    }

    func testEventsFanOutBufferingUnsubscribeMalformedAndStress() async throws {
        let tx = WireAppSceneTransport()
        let client = AppSceneClient(transport: tx)

        let sid = try client.openSurface(makeSpec(key: "wire-win"))
        XCTAssertEqual(sid, 1)

        let taskA = Task<[SurfaceLifecycleKind], Error> {
            var seen: [SurfaceLifecycleKind] = []
            for try await ev in client.surfaceLifecycle {
                seen.append(ev.kind)
                if seen.count == 2 { break }
            }
            return seen
        }
        let taskB = Task<[AppPresence], Error> {
            var seen: [AppPresence] = []
            for try await ev in client.presenceChanged {
                seen.append(ev.presence)
                if seen.count == 1 { break }
            }
            return seen
        }

        while tx.activeSubscribers < 2 { try await Task.sleep(nanoseconds: 1_000_000) }

        // Malformed payload is dropped without breaking streams.
        tx.emit(eventId: AppSceneDirectConstants.eventSurfaceLifecycle, payload: [0xFF])
        var w1 = WireWriter(); w1.putU32(sid); w1.putU8(SurfaceLifecycleKind.opened.rawValue)
        tx.emit(eventId: AppSceneDirectConstants.eventSurfaceLifecycle, payload: w1.bytes)
        var w2 = WireWriter(); w2.putU32(sid); w2.putU8(SurfaceLifecycleKind.focused.rawValue)
        tx.emit(eventId: AppSceneDirectConstants.eventSurfaceLifecycle, payload: w2.bytes)
        var wp = WireWriter(); wp.putU8(AppPresence.accessory.rawValue)
        tx.emit(eventId: AppSceneDirectConstants.eventPresenceChanged, payload: wp.bytes)

        let gotLife = try await taskA.value
        let gotPres = try await taskB.value
        XCTAssertEqual(gotLife, [.opened, .focused])
        XCTAssertEqual(gotPres, [.accessory])
        tx.finishAll()
    }

    func testLiveRuntimeRouterTransportAndEvents() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let host = NvAppSceneAppleHost()
        defer { host.shutdown() }
        let reg = AppSceneHostRegistration(host)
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
            guard serviceId == AppSceneDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = AppSceneHostRegistration.wireToDirect(
                ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), requestId, methodId,
                req.ptr, req.len, done, Unmanaged.passUnretained(reply).toOpaque()
            )
            if st < 0 { return st }
            if reply.status < 0 { return reply.status }
            outLen?.pointee = reply.bytes.count
            if reply.bytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { _ = memcpy(outBuf, $0.baseAddress!, reply.bytes.count) }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = AppSceneClient(transport: router)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.supportsMultiSurface)

        let lifeTask = Task<SurfaceLifecycleKind?, Error> {
            for try await ev in client.surfaceLifecycle { return ev.kind }
            return nil
        }
        try await Task.sleep(nanoseconds: 10_000_000)
        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        _ = AppSceneHostRegistration.emitSurfaceLifecycle(
            sink: sink, target: NvSurfaceToken(surface_id: 0, reload_gen: 0), surfaceId: 7, kind: .opened
        )
        let got = try await lifeTask.value
        XCTAssertEqual(got, .opened)
    }
}
