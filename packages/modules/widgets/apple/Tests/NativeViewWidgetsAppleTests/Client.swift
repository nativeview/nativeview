import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWidgetsHostApple
import WidgetsHybridAbi
import XCTest

private final class MemoryWidgetsHostProvider: WidgetsHostProvider, @unchecked Sendable {
    private let lock = NSLock()
    var reloads: [String?] = []
    var activities: [String: ActiveLiveActivityInfo] = [:]
    private var nextId = 1

    func reloadTimelines(surface: NvSurfaceToken, kind: String?) throws {
        lock.withLock { reloads.append(kind) }
    }

    func activeWidgets(surface: NvSurfaceToken) throws -> [ActiveWidgetInfo] {
        [ActiveWidgetInfo(kind: "todos", family: 1, instanceId: "todos:0", configId: "work")]
    }

    func sharedContainerDir(surface: NvSurfaceToken) throws -> String {
        "/tmp/nv-widgets-shared"
    }

    func startLiveActivity(surface: NvSurfaceToken, req: LiveActivityStartRequest) throws -> String {
        guard !req.kind.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        return lock.withLock {
            let id = "act-\(nextId)"
            nextId += 1
            activities[id] = ActiveLiveActivityInfo(
                activityId: id,
                kind: req.kind,
                rev: req.rev,
                isPromoted: true
            )
            return id
        }
    }

    func updateLiveActivity(surface: NvSurfaceToken, req: LiveActivityUpdateRequest) throws {
        try lock.withLock {
            guard var cur = activities[req.activityId] else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            cur.rev = req.rev
            activities[req.activityId] = cur
        }
    }

    func endLiveActivity(surface: NvSurfaceToken, req: LiveActivityEndRequest) throws {
        try lock.withLock {
            guard activities.removeValue(forKey: req.activityId) != nil else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        }
    }

    func liveActivityCapabilities(surface: NvSurfaceToken) throws -> LiveActivityCapabilities {
        LiveActivityCapabilities(
            supported: true,
            enabled: true,
            promotedEnabled: true,
            supportsProgressStyle: true,
            supportsRemotePush: true
        )
    }

    func activeLiveActivities(surface: NvSurfaceToken) throws -> [ActiveLiveActivityInfo] {
        lock.withLock { Array(activities.values) }
    }
}

private final class WireWidgetsTransport: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var nextId: UInt64 = 1
    private var subs: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
    let backend = MemoryWidgetsHostProvider()

    var subscriberCount: Int { lock.withLock { subs.count } }

    func emit(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(
            serviceId: WidgetsHostDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: payload
        )
        let list = lock.withLock { Array(subs.values) }
        for cont in list { cont.yield(ev) }
    }

    func finishAll() {
        let list = lock.withLock {
            let v = Array(subs.values)
            subs.removeAll()
            return v
        }
        for cont in list { cont.finish() }
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == WidgetsHostDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        var w = WireWriter()
        switch methodId {
        case WidgetsHostDirectConstants.methodReloadTimelines:
            let kind = try nvDecodeOptRawStr(request)
            try backend.reloadTimelines(surface: zero, kind: kind)
            return []
        case WidgetsHostDirectConstants.methodSharedContainerDir:
            return Array(try backend.sharedContainerDir(surface: zero).utf8)
        case WidgetsHostDirectConstants.methodLiveActivityCapabilities:
            try backend.liveActivityCapabilities(surface: zero).encodeWire(into: &w)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            let id = self.lock.withLock { () -> UInt64 in
                let i = self.nextId
                self.nextId += 1
                self.subs[i] = cont
                return i
            }
            cont.onTermination = { _ in
                _ = self.lock.withLock { self.subs.removeValue(forKey: id) }
            }
        }
    }
}

final class WidgetsHostClientTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        super.tearDown()
    }

    func testInProcessAndDefaultRegistry() throws {
        NvServiceRegistry.shared.clear()
        let provider = MemoryWidgetsHostProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: WidgetsHostDirectConstants.serviceId)

        let client = WidgetsHostClient()
        try client.reloadTimelines("todos")
        try client.reloadTimelines(nil)
        XCTAssertEqual(provider.reloads, ["todos", nil])

        let widgets = try client.activeWidgets()
        XCTAssertEqual(widgets.count, 1)
        XCTAssertEqual(widgets[0].kind, "todos")
        XCTAssertEqual(try client.sharedContainerDir(), "/tmp/nv-widgets-shared")
        XCTAssertTrue(try client.liveActivityCapabilities().supported)

        let aid = try client.startLiveActivity(LiveActivityStartRequest(
            kind: "celestial",
            instanceId: "main",
            rev: 1,
            stateBytes: [1, 2, 3],
            staleDateEpochS: nil,
            relevanceScore: 90,
            summary: nil
        ))
        XCTAssertEqual(aid, "act-1")
        try client.updateLiveActivity(LiveActivityUpdateRequest(
            activityId: aid,
            rev: 2,
            stateBytes: [4, 5],
            staleDateEpochS: nil,
            relevanceScore: 95,
            summary: nil
        ))
        let active = try client.activeLiveActivities()
        XCTAssertEqual(active.first?.rev, 2)

        try client.endLiveActivity(LiveActivityEndRequest(
            activityId: aid,
            finalRev: 3,
            finalStateBytes: [6],
            dismissalPolicy: .immediate,
            dismissAfterEpochS: nil,
            summary: nil
        ))
        XCTAssertTrue(try client.activeLiveActivities().isEmpty)
    }

    func testWireTransportEventsFanOutCancelAndMalformed() async throws {
        let tx = WireWidgetsTransport()
        let client = WidgetsHostClient(transport: tx)

        try client.reloadTimelines("focus")
        XCTAssertEqual(try client.sharedContainerDir(), "/tmp/nv-widgets-shared")
        XCTAssertTrue(try client.liveActivityCapabilities().supported)

        let taskA = Task<Int, Error> {
            var count = 0
            for try await _ in client.widgetsChanged {
                count += 1
                if count == 2 { break }
            }
            return count
        }
        let taskB = Task<Int, Error> {
            var count = 0
            for try await _ in client.widgetsChanged {
                count += 1
                if count == 1 { break }
            }
            return count
        }
        let taskTok = Task<String?, Error> {
            for try await ev in client.liveActivityPushToken { return "\(ev.activityId):\(ev.tokenHex)" }
            return nil
        }
        let taskPts = Task<String?, Error> {
            for try await ev in client.liveActivityPushToStartToken { return ev.tokenHex }
            return nil
        }
        let taskAct = Task<String?, Error> {
            for try await ev in client.liveActivityAction { return "\(ev.actionId)@\(ev.url ?? "")" }
            return nil
        }

        for _ in 0..<50 where tx.subscriberCount < 5 {
            try await Task.sleep(nanoseconds: 2_000_000)
        }
        XCTAssertEqual(tx.subscriberCount, 5)

        // Malformed wire payload is ignored without closing streams.
        tx.emit(eventId: WidgetsHostDirectConstants.eventLiveActivityAction, payload: [0xFF])

        tx.emit(eventId: WidgetsHostDirectConstants.eventWidgetsChanged, payload: [])
        var wTok = WireWriter()
        try wTok.putStr("act-1")
        try wTok.putStr("deadbeef")
        tx.emit(eventId: WidgetsHostDirectConstants.eventLiveActivityPushToken, payload: wTok.bytes)
        tx.emit(
            eventId: WidgetsHostDirectConstants.eventLiveActivityPushToStartToken,
            payload: Array("cafebabe".utf8)
        )
        var wAct = WireWriter()
        try wAct.putStr("act-1")
        try wAct.putStr("toggle")
        wAct.putBool(true)
        try wAct.putStr("nv://toggle")
        tx.emit(eventId: WidgetsHostDirectConstants.eventLiveActivityAction, payload: wAct.bytes)

        let countB = try await taskB.value
        XCTAssertEqual(countB, 1)

        tx.emit(eventId: WidgetsHostDirectConstants.eventWidgetsChanged, payload: [])

        let countA = try await taskA.value
        let tok = try await taskTok.value
        let pts = try await taskPts.value
        let act = try await taskAct.value
        XCTAssertEqual(countA, 2)
        XCTAssertEqual(tok, "act-1:deadbeef")
        XCTAssertEqual(pts, "cafebabe")
        XCTAssertEqual(act, "toggle@nv://toggle")
        tx.finishAll()
    }

    func testLiveRuntimeRouterTransport() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("failed to create runtime session")
            return
        }
        defer { rt.destroySession(handle) }
        let provider = MemoryWidgetsHostProvider()
        let reg = WidgetsHostHostRegistration(provider)
        _ = reg.register(
            with: rt.api.pointee.register_host_ops!,
            unregister: rt.api.pointee.unregister_host_ops
        )
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == WidgetsHostDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = WidgetsHostHostRegistration.wireToDirect(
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
        let client = WidgetsHostClient(transport: router)

        let dir = try client.sharedContainerDir()
        XCTAssertEqual(dir, "/tmp/nv-widgets-shared")

        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        let changedTask = Task<Bool, Error> {
            for try await _ in client.widgetsChanged { return true }
            return false
        }
        try await Task.sleep(nanoseconds: 10_000_000)
        _ = WidgetsHostHostRegistration.emitWidgetsChanged(
            sink: sink,
            target: NvSurfaceToken(surface_id: 0, reload_gen: 0)
        )
        let fired = try await changedTask.value
        XCTAssertTrue(fired)
    }
}
