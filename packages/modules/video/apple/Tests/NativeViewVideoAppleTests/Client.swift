import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewVideoApple
import XCTest

private final class MemoryVideoTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var nextSubId: UInt64 = 0
        var subs: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
        var unsubCount = 0
    }

    let host = AppleVideoHost(isolated: true)
    let state = NvLockedState(State())
    let bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy
    let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    init(bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded) {
        self.bufferingPolicy = bufferingPolicy
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == VideoDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        var w = WireWriter()
        switch methodId {
        case VideoDirectConstants.methodCapabilities:
            try host.capabilities(surface: surface).encodeWire(into: &w)
        case VideoDirectConstants.methodCreateSession:
            let cfg = try VideoPlayerConfig.decodeWire(from: &r)
            w.putU32(try host.createSession(surface: surface, config: cfg))
        case VideoDirectConstants.methodCloseSession:
            try host.closeSession(surface: surface, sessionId: try r.readU32())
        case VideoDirectConstants.methodSetSource:
            let sid = try r.readU32()
            try host.setSource(surface: surface, sessionId: sid, uri: try r.readStr())
        case VideoDirectConstants.methodPlay:
            try host.play(surface: surface, sessionId: try r.readU32())
        case VideoDirectConstants.methodPause:
            try host.pause(surface: surface, sessionId: try r.readU32())
        case VideoDirectConstants.methodSeekMs:
            let sid = try r.readU32()
            try host.seekMs(surface: surface, sessionId: sid, positionMs: try r.readU64())
        case VideoDirectConstants.methodSetVolume:
            let sid = try r.readU32()
            try host.setVolume(surface: surface, sessionId: sid, volume: try r.readF32())
        case VideoDirectConstants.methodSetMuted:
            let sid = try r.readU32()
            try host.setMuted(surface: surface, sessionId: sid, muted: try r.readBool())
        case VideoDirectConstants.methodSetLooping:
            let sid = try r.readU32()
            try host.setLooping(surface: surface, sessionId: sid, looping: try r.readBool())
        case VideoDirectConstants.methodSetPlaybackRate:
            let sid = try r.readU32()
            try host.setPlaybackRate(surface: surface, sessionId: sid, rate: try r.readF32())
        case VideoDirectConstants.methodSetAllowBackgroundAudio:
            let sid = try r.readU32()
            try host.setAllowBackgroundAudio(surface: surface, sessionId: sid, allow: try r.readBool())
        case VideoDirectConstants.methodSetProgressIntervalMs:
            let sid = try r.readU32()
            try host.setProgressIntervalMs(surface: surface, sessionId: sid, intervalMs: try r.readU32())
        case VideoDirectConstants.methodPlaybackState:
            try host.playbackState(surface: surface, sessionId: try r.readU32()).encodeWire(into: &w)
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return w.bytes
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: bufferingPolicy) { cont in
            let id = state.withLock { s -> UInt64 in
                s.nextSubId &+= 1
                s.subs[s.nextSubId] = cont
                return s.nextSubId
            }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { s in
                    if s.subs.removeValue(forKey: id) != nil { s.unsubCount += 1 }
                }
            }
        }
    }

    func emitRaw(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(
            serviceId: VideoDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: payload
        )
        let targets = state.withLock { Array($0.subs.values) }
        for c in targets { c.yield(ev) }
    }

    func emitProgress(sessionId: UInt32, positionMs: UInt64, durationMs: UInt64, bufferedMs: UInt64) throws {
        var w = WireWriter()
        try VideoProgressEvent(sessionId: sessionId, positionMs: positionMs, durationMs: durationMs, bufferedMs: bufferedMs).encodeWire(into: &w)
        emitRaw(eventId: VideoDirectConstants.eventProgress, payload: w.bytes)
    }

    func emitState(sessionId: UInt32, state: VideoPlaybackState) throws {
        var w = WireWriter()
        try VideoStateChangedEvent(sessionId: sessionId, state: state).encodeWire(into: &w)
        emitRaw(eventId: VideoDirectConstants.eventStateChanged, payload: w.bytes)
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

final class VideoClientTests: XCTestCase {
    func testAppleHostInProcessAndDefaultRegistryClient() throws {
        let host = AppleVideoHost(isolated: true)
        NvServiceRegistry.shared.registerProvider(host, for: VideoDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: VideoDirectConstants.serviceId) }

        let client = VideoClient()
        XCTAssertTrue(try client.capabilities().supported)

        let sid = try client.createSession(VideoPlayerConfig(sourceUri: "", volume: 0.75, playbackRate: 1.0))
        defer { try? client.closeSession(sid) }
        try client.setMuted(sessionId: sid, muted: true)
        try client.setLooping(sessionId: sid, looping: true)
        try client.setPlaybackRate(sessionId: sid, rate: 1.5)
        let snap = try client.playbackState(sid)
        XCTAssertTrue(snap.muted)
        XCTAssertTrue(snap.looping)
        XCTAssertEqual(snap.playbackRate, 1.5, accuracy: 0.01)

        XCTAssertThrowsError(try client.setPlaybackRate(sessionId: sid, rate: 0.0))
    }

    func testEventsFanOutBufferingUnsubscribeAndMalformedResilience() async throws {
        let tx = MemoryVideoTransport()
        let client = VideoClient(transport: tx)
        let sid = try client.createSession(VideoPlayerConfig(sourceUri: "", volume: 1.0, playbackRate: 1.0))
        defer { try? client.closeSession(sid) }

        let taskA = Task<[UInt64], Error> {
            var out: [UInt64] = []
            for try await ev in client.progress {
                out.append(ev.positionMs)
                if out.count == 1 { break }
            }
            return out
        }
        let taskB = Task<[UInt64], Error> {
            var out: [UInt64] = []
            for try await ev in client.progress {
                out.append(ev.positionMs)
                if out.count == 2 { break }
            }
            return out
        }
        let taskState = Task<[VideoPlaybackState], Error> {
            var out: [VideoPlaybackState] = []
            for try await ev in client.stateChanged {
                out.append(ev.state)
                if out.count == 1 { break }
            }
            return out
        }

        for _ in 0..<20 where tx.activeSubscribers < 3 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 3)

        tx.emitRaw(eventId: VideoDirectConstants.eventProgress, payload: [0xFF])
        try tx.emitProgress(sessionId: sid, positionMs: 1000, durationMs: 60000, bufferedMs: 10000)
        try tx.emitState(sessionId: sid, state: .playing)
        try tx.emitProgress(sessionId: sid, positionMs: 2000, durationMs: 60000, bufferedMs: 20000)

        let gotA = try await taskA.value
        let gotB = try await taskB.value
        let gotSt = try await taskState.value
        XCTAssertEqual(gotA, [1000])
        XCTAssertEqual(gotB, [1000, 2000])
        XCTAssertEqual(gotSt, [.playing])

        for _ in 0..<20 where tx.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(tx.activeSubscribers, 0)

        // Bounded bufferingNewest(2)
        let bounded = MemoryVideoTransport(bufferingPolicy: .bufferingNewest(2))
        let raw = bounded.events(serviceId: VideoDirectConstants.serviceId)
        for i in UInt64(1)...5 {
            try bounded.emitProgress(sessionId: sid, positionMs: i * 1000, durationMs: 60000, bufferedMs: 20000)
        }
        bounded.finishAll()
        var gotPos: [UInt64] = []
        for await ev in raw where ev.eventId == VideoDirectConstants.eventProgress {
            var r = WireReader(ev.payload)
            gotPos.append(try VideoProgressEvent.decodeWire(from: &r).positionMs)
        }
        XCTAssertEqual(gotPos, [4000, 5000])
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

        let host = AppleVideoHost(isolated: true)
        let reg = VideoHostRegistration(host)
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
            guard serviceId == VideoDirectConstants.serviceId else { return -2 }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = VideoHostRegistration.wireToDirect(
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
        let client = VideoClient(transport: router)

        XCTAssertTrue(try client.capabilities().supported)
        let sid = try client.createSession(VideoPlayerConfig(sourceUri: "", volume: 0.6, playbackRate: 1.0))
        XCTAssertEqual(try client.playbackState(sid).volume, 0.6, accuracy: 0.01)

        let stream = client.progress
        let reader = Task<UInt64?, Error> {
            for try await ev in stream { return ev.positionMs }
            return nil
        }
        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        XCTAssertGreaterThanOrEqual(
            VideoHostRegistration.emitProgress(
                sink: sink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                sessionId: sid,
                positionMs: 4200,
                durationMs: 60000,
                bufferedMs: 15000
            ),
            0
        )
        let gotPos = try await reader.value
        XCTAssertEqual(gotPos, 4200)
        try client.closeSession(sid)
    }
}
