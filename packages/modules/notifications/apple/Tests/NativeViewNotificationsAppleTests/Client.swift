import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewNotificationsApple
import XCTest

private final class MemoryNotificationsProvider: NotificationsProvider, @unchecked Sendable {
    private struct State {
        var permission: NotificationPermission = .notDetermined
        var delivered: [String] = []
        var pushReg: PushRegistration? = nil
    }
    private let state = NvLockedState<State>(State())

    func capabilities(surface _: NvSurfaceToken) throws -> NotificationsCapabilities {
        NotificationsCapabilities(
            supportsScheduling: true,
            supportsActionButtons: true,
            supportsChannels: true,
            maxActions: 4,
            maxAttachments: 4,
            pushTransport: .custom
        )
    }

    func checkPermission(surface _: NvSurfaceToken) throws -> NotificationPermission {
        state.withLock { $0.permission }
    }

    func requestPermission(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        completion onDone: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) {
        let perm: NotificationPermission = state.withLock {
            $0.permission = .granted
            return $0.permission
        }
        onDone(.success(perm))
    }

    func scheduleOrShow(surface _: NvSurfaceToken, request: NotificationRequest) throws {
        guard !request.id.isEmpty, !request.title.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        state.withLock {
            if !$0.delivered.contains(request.id) { $0.delivered.append(request.id) }
        }
    }

    func cancelNotification(surface _: NvSurfaceToken, id: String) throws {
        state.withLock { $0.delivered.removeAll { $0 == id } }
    }

    func cancelAll(surface _: NvSurfaceToken) throws {
        state.withLock { $0.delivered.removeAll() }
    }

    func cancelAllPackage(surface _: NvSurfaceToken) throws {
        state.withLock { $0.delivered.removeAll() }
    }

    func listPending(surface _: NvSurfaceToken) throws -> [PendingNotificationInfo] { [] }
    func listDelivered(surface _: NvSurfaceToken) throws -> [String] { state.withLock { $0.delivered } }
    func upsertChannel(surface _: NvSurfaceToken, channel _: NotificationChannelSpec) throws {}
    func deleteChannel(surface _: NvSurfaceToken, channelId _: String) throws {}
    func setBadgeCount(surface _: NvSurfaceToken, count _: UInt32?) throws {}
    func setForegroundPresentation(surface _: NvSurfaceToken, policy _: ForegroundPresentation) throws {}

    func registerPush(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        config _: PushRegisterConfig,
        completion onDone: @escaping @Sendable (Result<PushRegistration, DirectError>) -> Void
    ) {
        let reg = PushRegistration(transport: .apns, token: "swift-apns-1", webPushP256dh: nil, webPushAuth: nil, sandbox: true)
        state.withLock { $0.pushReg = reg }
        onDone(.success(reg))
    }

    func unregisterPush(surface _: NvSurfaceToken, requestId _: UInt64, completion onDone: @escaping @Sendable (Result<Void, DirectError>) -> Void) {
        state.withLock { $0.pushReg = nil }
        onDone(.success(()))
    }

    func currentPushRegistration(surface _: NvSurfaceToken) throws -> PushRegistration? { state.withLock { $0.pushReg } }
    func pollEvents(surface _: NvSurfaceToken) throws -> [NotificationEventRecord] { [] }
    func pollPushMessages(surface _: NvSurfaceToken) throws -> [PushMessageRecord] { [] }
}

private final class MockNotificationsTransport: NvServiceTransport, @unchecked Sendable {
    private struct BusState {
        var nextId: UInt64 = 1
        var continuations: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
        var retained: [UInt32: [UInt8]] = [:]
    }
    private let provider: MemoryNotificationsProvider
    private let bus = NvLockedState<BusState>(BusState())

    init(provider: MemoryNotificationsProvider) {
        self.provider = provider
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == NotificationsDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        var w = WireWriter()
        switch methodId {
        case NotificationsDirectConstants.methodCheckPermission:
            w.putU8(try provider.checkPermission(surface: token).rawValue)
            return w.bytes
        case NotificationsDirectConstants.methodScheduleOrShow:
            var r = WireReader(request)
            let req = try NotificationRequest.decodeWire(from: &r)
            try r.requireEnd()
            try provider.scheduleOrShow(surface: token, request: req)
            return []
        case NotificationsDirectConstants.methodListDelivered:
            let ids = try provider.listDelivered(surface: token)
            w.putU32(UInt32(ids.count))
            for id in ids { try w.putStr(id) }
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        guard serviceId == NotificationsDirectConstants.serviceId else {
            return AsyncStream { $0.finish() }
        }
        return AsyncStream { cont in
            let (id, retainedSnapshot) = bus.withLock { state -> (UInt64, [(UInt32, [UInt8])]) in
                let cur = state.nextId
                state.nextId += 1
                state.continuations[cur] = cont
                let snap = state.retained.map { ($0.key, $0.value) }
                return (cur, snap)
            }
            for (eid, pay) in retainedSnapshot {
                cont.yield(NvRawHostEvent(serviceId: serviceId, eventId: eid, flags: 1, payload: pay))
            }
            cont.onTermination = { [weak self] _ in
                _ = self?.bus.withLock { $0.continuations.removeValue(forKey: id) }
            }
        }
    }

    func emit(eventId: UInt32, payload: [UInt8], retained: Bool = false) {
        let targets = bus.withLock { state -> [AsyncStream<NvRawHostEvent>.Continuation] in
            if retained { state.retained[eventId] = payload }
            return Array(state.continuations.values)
        }
        let item = NvRawHostEvent(
            serviceId: NotificationsDirectConstants.serviceId,
            eventId: eventId,
            flags: retained ? 1 : 0,
            payload: payload
        )
        for c in targets { c.yield(item) }
    }

    func finishAll() {
        let targets = bus.withLock { state -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let all = Array(state.continuations.values)
            state.continuations.removeAll()
            return all
        }
        for c in targets { c.finish() }
    }
}

final class NotificationsClientTests: XCTestCase {
    func testInProcessAndDefaultRegistryClient() async throws {
        let provider = MemoryNotificationsProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: NotificationsDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: NotificationsDirectConstants.serviceId) }

        let client = NotificationsClient()
        XCTAssertTrue(try client.capabilities().supportsScheduling)
        XCTAssertEqual(try client.checkPermission(), .notDetermined)
        let perm = try await client.requestPermission()
        XCTAssertEqual(perm, .granted)

        try client.scheduleOrShow(NotificationRequest(id: "sw-1", title: "Hello", body: "World"))
        XCTAssertEqual(try client.listDelivered(), ["sw-1"])
        try client.cancelNotification("sw-1")
        XCTAssertEqual(try client.listDelivered(), [])
    }

    func testMockTransportAllSixEventsFanOutUnsubscribeRetainedMalformedAndStress() async throws {
        let provider = MemoryNotificationsProvider()
        let tx = MockNotificationsTransport(provider: provider)
        let client = NotificationsClient(transport: tx)

        // Emit retained events before subscribing.
        var wTok = WireWriter()
        try NotificationsPushTokenChangedEvent(
            registration: PushRegistration(transport: .apns, token: "apns-retained", webPushP256dh: nil, webPushAuth: nil, sandbox: false)
        ).encodeWire(into: &wTok)
        tx.emit(eventId: NotificationsDirectConstants.eventPushTokenChanged, payload: wTok.bytes, retained: true)
        tx.emit(eventId: NotificationsDirectConstants.eventLivePushToStartToken, payload: Array("pts-hex".utf8), retained: true)

        var tokIter = client.pushTokenChanged.makeAsyncIterator()
        let gotTok = try await tokIter.next()
        XCTAssertEqual(gotTok?.registration.token, "apns-retained")

        var ptsIter = client.livePushToStartToken.makeAsyncIterator()
        let gotPts = try await ptsIter.next()
        XCTAssertEqual(gotPts?.tokenHex, "pts-hex")

        // Fan-out + unsubscribe on dismissed.
        let s1Box = NvLockedState<[String]>([])
        let s2Box = NvLockedState<[String]>([])
        let task1 = Task {
            for try await ev in client.dismissed {
                s1Box.withLock { $0.append(ev.id) }
                break
            }
        }
        let task2 = Task {
            for try await ev in client.dismissed {
                s2Box.withLock { $0.append(ev.id) }
                if s2Box.withLock({ $0.count }) == 2 { break }
            }
        }
        try await Task.sleep(for: .milliseconds(20))
        tx.emit(eventId: NotificationsDirectConstants.eventDismissed, payload: Array("d-1".utf8))
        try await task1.value
        tx.emit(eventId: NotificationsDirectConstants.eventDismissed, payload: Array("d-2".utf8))
        try await task2.value
        XCTAssertEqual(s1Box.withLock { $0 }, ["d-1"])
        XCTAssertEqual(s2Box.withLock { $0 }, ["d-1", "d-2"])

        // Malformed payload resilience + clicked + pushReceived + livePushToken.
        let clickTask = Task { () throws -> String? in
            for try await ev in client.clicked { return ev.event.id }
            return nil
        }
        let pushTask = Task { () throws -> String? in
            for try await ev in client.pushReceived { return ev.message.id }
            return nil
        }
        let liveTask = Task { () throws -> String? in
            for try await ev in client.livePushToken { return "\(ev.id):\(ev.tokenHex)" }
            return nil
        }
        try await Task.sleep(for: .milliseconds(20))
        tx.emit(eventId: NotificationsDirectConstants.eventClicked, payload: [0xFF, 0xFE, 0xFD])
        var wClick = WireWriter()
        try NotificationsClickedEvent(event: NotificationEventRecord(kind: .clicked, id: "c-ok", foreground: true)).encodeWire(into: &wClick)
        tx.emit(eventId: NotificationsDirectConstants.eventClicked, payload: wClick.bytes)

        var wPush = WireWriter()
        try NotificationsPushReceivedEvent(message: PushMessageRecord(id: "p-1", title: "Hi", receivedUnixMs: 1)).encodeWire(into: &wPush)
        tx.emit(eventId: NotificationsDirectConstants.eventPushReceived, payload: wPush.bytes)

        var wLive = WireWriter()
        try NotificationsLivePushTokenEvent(id: "dl-1", tokenHex: "cafe").encodeWire(into: &wLive)
        tx.emit(eventId: NotificationsDirectConstants.eventLivePushToken, payload: wLive.bytes)

        let gotClick = try await clickTask.value
        let gotPush = try await pushTask.value
        let gotLive = try await liveTask.value
        XCTAssertEqual(gotClick, "c-ok")
        XCTAssertEqual(gotPush, "p-1")
        XCTAssertEqual(gotLive, "dl-1:cafe")

        // Stress: 200 rapid dismissed events in order.
        let stressTask = Task { () throws -> [String] in
            var out: [String] = []
            for try await ev in client.dismissed {
                out.append(ev.id)
                if out.count == 200 { break }
            }
            return out
        }
        try await Task.sleep(for: .milliseconds(20))
        for i in 0..<200 {
            tx.emit(eventId: NotificationsDirectConstants.eventDismissed, payload: Array("s-\(i)".utf8))
        }
        let stressOut = try await stressTask.value
        XCTAssertEqual(stressOut.count, 200)
        XCTAssertEqual(stressOut.first, "s-0")
        XCTAssertEqual(stressOut.last, "s-199")
        tx.finishAll()
    }

    func testLiveRuntimeRouterClientAndEventsAcrossLibNvRuntime() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = MemoryNotificationsProvider()
        let reg = NotificationsHostRegistration(provider)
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
            guard serviceId == NotificationsDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = NotificationsHostRegistration.wireToDirect(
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
        let client = NotificationsClient(transport: router)
        XCTAssertEqual(try client.checkPermission(), .notDetermined)

        let task = Task { () throws -> String? in
            for try await ev in client.dismissed { return ev.id }
            return nil
        }
        try await Task.sleep(for: .milliseconds(20))
        let bytes = Array("rt-swift-1".utf8)
        let rc: Int32 = bytes.withUnsafeBufferPointer { buf in
            let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
            return rt.api.pointee.push_host_event(
                handle,
                NotificationsDirectConstants.serviceId,
                NotificationsDirectConstants.eventDismissed,
                slice
            )
        }
        XCTAssertEqual(rc, 0)
        let got = try await task.value
        XCTAssertEqual(got, "rt-swift-1")
    }
}
