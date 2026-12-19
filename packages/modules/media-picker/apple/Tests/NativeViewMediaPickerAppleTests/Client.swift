import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMediaPickerApple
import XCTest

private func makeItem(_ id: String, uri: String, kind: MediaKind = .image) -> PickedMedia {
    PickedMedia(
        assetId: id,
        uriOrPath: uri,
        mimeType: kind == .video ? "video/mp4" : "image/jpeg",
        kind: kind,
        width: 1200,
        height: 900,
        durationMs: kind == .video ? 3000 : 0,
        fileSizeBytes: 8192,
        thumbnailUri: "file:///tmp/thumb.jpg"
    )
}

private final class StubMediaPickerProvider: MediaPickerProvider, @unchecked Sendable {
    struct State {
        var nextId: UInt32 = 1
        var sessions: [UInt32: EmbeddedPickerOptions] = [:]
        var cancelledIds: [UInt64] = []
        var deferPick = false
        var deferredPick: (@Sendable (Result<[PickedMedia], DirectError>) -> Void)?
    }

    let state = NvLockedState(State())

    func capabilities(surface _: NvSurfaceToken) throws -> MediaPickerCapabilities {
        MediaPickerCapabilities(
            supportsPhotoPicker: true,
            supportsEmbeddedPicker: true,
            supportsSystemCamera: true,
            supportsVideo: true,
            supportsMultiSelect: true,
            supportsOrderedSelection: true
        )
    }

    func pickMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: MediaPickerOptions,
        completion: @escaping @Sendable (Result<[PickedMedia], DirectError>) -> Void
    ) {
        if opts.maxSelection > 100 {
            completion(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }
        let deferred = state.withLock { s -> Bool in
            if s.deferPick {
                s.deferredPick = completion
                return true
            }
            return false
        }
        if !deferred {
            completion(.success([makeItem("swift-1", uri: "file:///tmp/swift-1.jpg")]))
        }
    }

    func captureMedia(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: SystemCaptureOptions,
        completion: @escaping @Sendable (Result<PickedMedia?, DirectError>) -> Void
    ) {
        if opts.facing == .front {
            completion(.success(nil))
            return
        }
        completion(.success(makeItem("swift-cap", uri: "file:///tmp/cap.jpg")))
    }

    func openEmbedded(surface _: NvSurfaceToken, opts: EmbeddedPickerOptions) throws -> UInt32 {
        state.withLock { s in
            let id = s.nextId
            s.nextId += 1
            s.sessions[id] = opts
            return id
        }
    }

    func updateEmbedded(surface _: NvSurfaceToken, pickerId: UInt32, opts: EmbeddedPickerOptions) throws {
        try state.withLock { s in
            guard s.sessions[pickerId] != nil else { throw DirectError.status(ModStatus.notFound.rawValue) }
            s.sessions[pickerId] = opts
        }
    }

    func deselectItems(surface _: NvSurfaceToken, pickerId: UInt32, assetIds _: [String]) throws {
        try state.withLock { s in
            guard s.sessions[pickerId] != nil else { throw DirectError.status(ModStatus.notFound.rawValue) }
        }
    }

    func closeEmbedded(surface _: NvSurfaceToken, pickerId: UInt32) throws {
        try state.withLock { s in
            guard s.sessions.removeValue(forKey: pickerId) != nil else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
        }
    }

    func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        let cb = state.withLock { s -> (@Sendable (Result<[PickedMedia], DirectError>) -> Void)? in
            s.cancelledIds.append(requestId)
            let c = s.deferredPick
            s.deferredPick = nil
            return c
        }
        cb?(.failure(.status(ModStatus.cancelled.rawValue)))
    }
}

private final class MemoryMediaPickerTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var nextId: UInt32 = 10
        var nextSubId: UInt64 = 0
        var subs: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
        var unsubCount = 0
    }

    let state = NvLockedState(State())
    let bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy

    init(bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded) {
        self.bufferingPolicy = bufferingPolicy
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == MediaPickerDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case MediaPickerDirectConstants.methodCapabilities:
            try MediaPickerCapabilities(supportsPhotoPicker: true, supportsEmbeddedPicker: true).encodeWire(into: &w)
        case MediaPickerDirectConstants.methodOpenEmbedded:
            let id = state.withLock { s -> UInt32 in let v = s.nextId; s.nextId += 1; return v }
            w.putU32(id)
        case MediaPickerDirectConstants.methodUpdateEmbedded,
             MediaPickerDirectConstants.methodDeselectItems,
             MediaPickerDirectConstants.methodCloseEmbedded:
            var r = WireReader(request)
            let id = try r.readU32()
            if id == 0 { throw DirectError.status(ModStatus.notFound.rawValue) }
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return w.bytes
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request _: [UInt8]) async throws -> [UInt8] {
        guard serviceId == MediaPickerDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case MediaPickerDirectConstants.methodPickMedia:
            try w.putLen(1)
            try makeItem("wire-1", uri: "file:///wire.jpg").encodeWire(into: &w)
        case MediaPickerDirectConstants.methodCaptureMedia:
            w.putBool(true)
            try makeItem("wire-cap", uri: "file:///wire-cap.mp4", kind: .video).encodeWire(into: &w)
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return w.bytes
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: bufferingPolicy) { cont in
            let subId = state.withLock { s -> UInt64 in
                s.nextSubId &+= 1
                s.subs[s.nextSubId] = cont
                return s.nextSubId
            }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { s in
                    if s.subs.removeValue(forKey: subId) != nil { s.unsubCount += 1 }
                }
            }
        }
    }

    func emitRaw(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(
            serviceId: MediaPickerDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: payload
        )
        let targets = state.withLock { Array($0.subs.values) }
        for c in targets { c.yield(ev) }
    }

    func emitSelection(pickerId: UInt32, items: [PickedMedia]) throws {
        var w = WireWriter()
        try MediaPickerSelectionChangedEvent(pickerId: pickerId, items: items).encodeWire(into: &w)
        emitRaw(eventId: MediaPickerDirectConstants.eventSelectionChanged, payload: w.bytes)
    }

    func emitClosed(pickerId: UInt32, reason: EmbeddedCloseReason) throws {
        var w = WireWriter()
        try MediaPickerEmbeddedClosedEvent(pickerId: pickerId, reason: reason).encodeWire(into: &w)
        emitRaw(eventId: MediaPickerDirectConstants.eventEmbeddedClosed, payload: w.bytes)
    }

    func finishAll() {
        let targets = state.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let all = Array(s.subs.values)
            s.subs.removeAll()
            return all
        }
        for c in targets { c.finish() }
    }

    var activeSubscribers: Int { state.withLock { $0.subs.count } }
}

final class MediaPickerClientTests: XCTestCase {
    func testAppleHostAndDefaultRegistryClient() async throws {
        let appleHost = AppleMediaPickerHost()
        let appleClient = MediaPickerClient(provider: appleHost)
        let appleCaps = try appleClient.capabilities()
        XCTAssertTrue(appleCaps.supportsPhotoPicker)

        let stub = StubMediaPickerProvider()
        NvServiceRegistry.shared.registerProvider(stub, for: MediaPickerDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: MediaPickerDirectConstants.serviceId) }

        let client = MediaPickerClient()
        let picked = try await client.pickMedia(MediaPickerOptions(filter: .images, maxSelection: 3))
        XCTAssertEqual(picked.map(\.assetId), ["swift-1"])

        let captured = try await client.captureMedia(SystemCaptureOptions(mode: .photo, facing: .back))
        XCTAssertEqual(captured?.assetId, "swift-cap")
        let cancelledCap = try await client.captureMedia(SystemCaptureOptions(mode: .photo, facing: .front))
        XCTAssertNil(cancelledCap)

        // Task cancellation routes to provider.cancel
        stub.state.withLock { $0.deferPick = true }
        let task = Task {
            try await client.pickMedia(MediaPickerOptions(filter: .images, maxSelection: 1))
        }
        try await Task.sleep(nanoseconds: 15_000_000)
        task.cancel()
        do {
            _ = try await task.value
            XCTFail("expected cancelled error")
        } catch {
            XCTAssertFalse(stub.state.withLock { $0.cancelledIds.isEmpty })
        }
        stub.state.withLock { $0.deferPick = false }

        let pid = try client.openEmbedded(EmbeddedPickerOptions(filter: .images, maxSelection: 4))
        try client.updateEmbedded(pickerId: pid, opts: EmbeddedPickerOptions(filter: .imagesAndVideos, maxSelection: 8))
        try client.deselectItems(pickerId: pid, assetIds: ["swift-1"])
        try client.closeEmbedded(pid)
        XCTAssertThrowsError(try client.closeEmbedded(pid))
    }

    func testEventsFanOutBufferingUnsubscribeAndMalformedResilience() async throws {
        let tx = MemoryMediaPickerTransport()
        let client = MediaPickerClient(transport: tx)

        let picked = try await client.pickMedia(MediaPickerOptions(filter: .images, maxSelection: 2))
        XCTAssertEqual(picked.first?.assetId, "wire-1")
        let pid = try client.openEmbedded(EmbeddedPickerOptions(filter: .images, maxSelection: 2))

        let taskA = Task<[Int], Error> {
            var out: [Int] = []
            for try await ev in client.selectionChanged {
                out.append(ev.items.count)
                if out.count == 1 { break }
            }
            return out
        }
        let taskB = Task<[Int], Error> {
            var out: [Int] = []
            for try await ev in client.selectionChanged {
                out.append(ev.items.count)
                if out.count == 2 { break }
            }
            return out
        }
        let taskClose = Task<[EmbeddedCloseReason], Error> {
            var out: [EmbeddedCloseReason] = []
            for try await ev in client.embeddedClosed {
                out.append(ev.reason)
                if out.count == 1 { break }
            }
            return out
        }

        for _ in 0..<20 where tx.activeSubscribers < 3 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 3)

        tx.emitRaw(eventId: MediaPickerDirectConstants.eventSelectionChanged, payload: [0xFF, 0x00])
        try tx.emitSelection(pickerId: pid, items: [makeItem("a", uri: "file:///a.jpg")])
        try tx.emitClosed(pickerId: pid, reason: .userDismissed)
        try tx.emitSelection(pickerId: pid, items: [makeItem("a", uri: "file:///a.jpg"), makeItem("b", uri: "file:///b.jpg")])

        let gotA = try await taskA.value
        let gotB = try await taskB.value
        let gotClose = try await taskClose.value
        XCTAssertEqual(gotA, [1])
        XCTAssertEqual(gotB, [1, 2])
        XCTAssertEqual(gotClose, [.userDismissed])

        for _ in 0..<20 where tx.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 0)

        // Bounded bufferingNewest(2) drops oldest under burst
        let boundedTx = MemoryMediaPickerTransport(bufferingPolicy: .bufferingNewest(2))
        let raw = boundedTx.events(serviceId: MediaPickerDirectConstants.serviceId)
        for i in UInt32(1)...5 {
            try boundedTx.emitSelection(pickerId: i, items: [])
        }
        boundedTx.finishAll()
        var ids: [UInt32] = []
        for await ev in raw where ev.eventId == MediaPickerDirectConstants.eventSelectionChanged {
            var r = WireReader(ev.payload)
            ids.append(try MediaPickerSelectionChangedEvent.decodeWire(from: &r).pickerId)
        }
        XCTAssertEqual(ids, [4, 5])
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

        let stub = StubMediaPickerProvider()
        let reg = MediaPickerHostRegistration(stub)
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
            guard serviceId == MediaPickerDirectConstants.serviceId else { return -2 }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = MediaPickerHostRegistration.wireToDirect(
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
        let client = MediaPickerClient(transport: router)

        XCTAssertTrue(try client.capabilities().supportsPhotoPicker)
        let pid = try client.openEmbedded(EmbeddedPickerOptions(filter: .images, maxSelection: 3))
        XCTAssertEqual(pid, 1)

        let stream = client.selectionChanged
        let reader = Task<UInt32?, Error> {
            for try await ev in stream { return ev.pickerId }
            return nil
        }
        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        XCTAssertGreaterThanOrEqual(
            MediaPickerHostRegistration.emitSelectionChanged(
                sink: sink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                pickerId: pid,
                items: [makeItem("rt-1", uri: "file:///rt.jpg")]
            ),
            0
        )
        let gotPid = try await reader.value
        XCTAssertEqual(gotPid, pid)
        try client.closeEmbedded(pid)
    }
}
