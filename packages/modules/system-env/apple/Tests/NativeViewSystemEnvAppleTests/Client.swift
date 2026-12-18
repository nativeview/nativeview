import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSystemEnvApple
import XCTest

private final class StubSystemEnvHost: SystemEnvProvider, @unchecked Sendable {
    private let state: NvLockedState<(RawThemeSnapshot, LocaleSnapshot)>

    init(theme: RawThemeSnapshot, locale: LocaleSnapshot) {
        self.state = NvLockedState((theme, locale))
    }

    func getTheme(surface _: NvSurfaceToken) throws -> RawThemeSnapshot {
        state.withLock { $0.0 }
    }

    func getLocale(surface _: NvSurfaceToken) throws -> LocaleSnapshot {
        state.withLock { $0.1 }
    }
}

/// In-memory wire-level `NvServiceTransport` supporting multi-subscriber push events, bounded
/// buffering policy, and unsubscribe tracking.
private final class MemorySystemEnvTransport: NvServiceTransport, @unchecked Sendable {
    struct State {
        var theme: RawThemeSnapshot
        var locale: LocaleSnapshot
        var nextSubId: UInt64 = 0
        var subscribers: [UInt64: (UInt32, AsyncStream<NvRawHostEvent>.Continuation)] = [:]
        var unsubscribeCount: Int = 0
    }

    let state: NvLockedState<State>
    let bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy

    init(
        theme: RawThemeSnapshot = RawThemeSnapshot(
            colorScheme: .dark,
            contrast: .high,
            reducedMotion: true,
            reducedTransparency: false,
            accentRgba: 0x007A_FFFF,
            fontScaleX1000: 1250,
            scaleFactorX100: 200
        ),
        locale: LocaleSnapshot = LocaleSnapshot(
            tag: "ja-JP",
            language: "ja",
            region: "JP",
            textDirection: .ltr,
            uses24hClock: true,
            timezone: "Asia/Tokyo"
        ),
        bufferingPolicy: AsyncStream<NvRawHostEvent>.Continuation.BufferingPolicy = .unbounded
    ) {
        self.state = NvLockedState(State(theme: theme, locale: locale))
        self.bufferingPolicy = bufferingPolicy
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request _: [UInt8]) throws -> [UInt8] {
        guard serviceId == SystemEnvDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return try state.withLock { s in
            var w = WireWriter()
            switch methodId {
            case SystemEnvDirectConstants.methodGetTheme:
                try s.theme.encodeWire(into: &w)
            case SystemEnvDirectConstants.methodGetLocale:
                try s.locale.encodeWire(into: &w)
            default:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
            return w.bytes
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream(bufferingPolicy: bufferingPolicy) { cont in
            let subId = state.withLock { s -> UInt64 in
                s.nextSubId &+= 1
                let id = s.nextSubId
                s.subscribers[id] = (serviceId, cont)
                return id
            }
            cont.onTermination = { [weak self] _ in
                guard let self else { return }
                self.state.withLock { s in
                    if s.subscribers.removeValue(forKey: subId) != nil {
                        s.unsubscribeCount += 1
                    }
                }
            }
        }
    }

    func emitRaw(eventId: UInt32, flags: UInt32 = nvDirectEventFlagRetained, payload: [UInt8]) {
        let ev = NvRawHostEvent(
            serviceId: SystemEnvDirectConstants.serviceId,
            eventId: eventId,
            flags: flags,
            payload: payload
        )
        let targets = state.withLock { s in
            s.subscribers.values.compactMap { svc, cont in
                svc == SystemEnvDirectConstants.serviceId ? cont : nil
            }
        }
        for cont in targets {
            cont.yield(ev)
        }
    }

    func emitTheme(_ snap: RawThemeSnapshot) throws {
        var w = WireWriter()
        try SystemEnvThemeChangedEvent(snapshot: snap).encodeWire(into: &w)
        emitRaw(eventId: SystemEnvDirectConstants.eventThemeChanged, payload: w.bytes)
    }

    func emitLocale(_ loc: LocaleSnapshot) throws {
        var w = WireWriter()
        try SystemEnvLocaleChangedEvent(locale: loc).encodeWire(into: &w)
        emitRaw(eventId: SystemEnvDirectConstants.eventLocaleChanged, payload: w.bytes)
    }

    func finishAll() {
        let targets = state.withLock { s -> [AsyncStream<NvRawHostEvent>.Continuation] in
            let all = Array(s.subscribers.values.map(\.1))
            s.subscribers.removeAll()
            return all
        }
        for cont in targets {
            cont.finish()
        }
    }

    var activeSubscribers: Int {
        state.withLock { $0.subscribers.count }
    }
}

final class SystemEnvClientTests: XCTestCase {
    func testInProcessAppleSystemEnvClientReadsRealOsThemeAndLocale() throws {
        let host = AppleSystemEnvHost()
        let client = SystemEnvClient(provider: host)

        let theme = try client.getTheme()
        XCTAssertTrue([.unspecified, .light, .dark].contains(theme.colorScheme))
        XCTAssertGreaterThan(theme.fontScaleX1000, 0)

        let locale = try client.getLocale()
        XCTAssertFalse(locale.language.isEmpty)
        XCTAssertFalse(locale.timezone.isEmpty)
    }

    func testAsyncSequenceMultiSubscriberUnsubscribeAndMalformedResilience() async throws {
        let transport = MemorySystemEnvTransport()
        let client = SystemEnvClient(transport: transport)

        let theme0 = try client.getTheme()
        XCTAssertEqual(theme0.colorScheme, .dark)
        XCTAssertEqual(theme0.contrast, .high)
        let locale0 = try client.getLocale()
        XCTAssertEqual(locale0.tag, "ja-JP")
        XCTAssertTrue(locale0.uses24hClock)

        // Two independent theme subscribers + one locale subscriber.
        let taskA = Task<[RawColorScheme], Error> {
            var got: [RawColorScheme] = []
            for try await ev in client.themeChanged {
                got.append(ev.snapshot.colorScheme)
                if got.count == 1 { break } // Early break drops the stream and unsubscribes A while B continues.
            }
            return got
        }
        let taskB = Task<[RawColorScheme], Error> {
            var got: [RawColorScheme] = []
            for try await ev in client.themeChanged {
                got.append(ev.snapshot.colorScheme)
                if got.count == 2 { break }
            }
            return got
        }
        let taskLoc = Task<[String], Error> {
            var got: [String] = []
            for try await ev in client.localeChanged {
                got.append(ev.locale.tag)
                if got.count == 1 { break }
            }
            return got
        }

        // Wait up to 200ms for all 3 subscriber tasks to subscribe.
        for _ in 0..<20 where transport.activeSubscribers < 3 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(transport.activeSubscribers, 3)

        // Emit malformed payload + two valid theme events + one locale event.
        transport.emitRaw(eventId: SystemEnvDirectConstants.eventThemeChanged, payload: [99, 0, 0])
        try transport.emitTheme(RawThemeSnapshot(colorScheme: .dark, accentRgba: 0x1122_33FF, fontScaleX1000: 1100, scaleFactorX100: 200))
        try transport.emitLocale(LocaleSnapshot(tag: "ar-EG", language: "ar", region: "EG", textDirection: .rtl, uses24hClock: true, timezone: "Africa/Cairo"))
        try transport.emitTheme(RawThemeSnapshot(colorScheme: .light, accentRgba: 0x4455_66FF, fontScaleX1000: 1200, scaleFactorX100: 200))

        let gotA = try await taskA.value
        let gotB = try await taskB.value
        let gotLoc = try await taskLoc.value

        XCTAssertEqual(gotA, [.dark])
        XCTAssertEqual(gotB, [.dark, .light])
        XCTAssertEqual(gotLoc, ["ar-EG"])

        // Wait up to 200ms for AsyncStream onTermination tasks to unwind cleanly.
        for _ in 0..<20 where transport.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(transport.activeSubscribers, 0)
        XCTAssertEqual(transport.state.withLock { $0.unsubscribeCount }, 3)
    }

    func testBackpressureBufferingNewestAndTaskCancellation() async throws {
        // Transport configured with `.bufferingNewest(2)` drops older events during a burst.
        let transport = MemorySystemEnvTransport(bufferingPolicy: .bufferingNewest(2))
        let rawStream = transport.events(serviceId: SystemEnvDirectConstants.serviceId)
        for i in UInt16(1)...5 {
            try transport.emitTheme(RawThemeSnapshot(colorScheme: .dark, fontScaleX1000: 1000 + i * 100, scaleFactorX100: 200))
        }
        transport.finishAll()

        var scales: [UInt16] = []
        for await item in rawStream where item.eventId == SystemEnvDirectConstants.eventThemeChanged {
            var r = WireReader(item.payload)
            let ev = try SystemEnvThemeChangedEvent.decodeWire(from: &r)
            scales.append(ev.snapshot.fontScaleX1000)
        }
        XCTAssertEqual(scales, [1400, 1500])

        // Task cancellation unsubscribes an idle `for await` listener cleanly.
        let transport2 = MemorySystemEnvTransport()
        let client2 = SystemEnvClient(transport: transport2)
        let stream = client2.themeChanged
        XCTAssertEqual(transport2.activeSubscribers, 1)
        let idleTask = Task {
            for try await _ in stream {}
        }
        try await Task.sleep(nanoseconds: 10_000_000)
        idleTask.cancel()
        _ = await idleTask.result
        for _ in 0..<20 where transport2.activeSubscribers > 0 {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(transport2.activeSubscribers, 0)
    }

    func testLiveRuntimeRouterTransportDeliversRetainedAndPushEvents() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset: build `nativeview-runtime-cdylib` and export NV_RUNTIME_LIB")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let stubHost = StubSystemEnvHost(
            theme: RawThemeSnapshot(
                colorScheme: .dark,
                contrast: .high,
                reducedMotion: true,
                reducedTransparency: false,
                accentRgba: 0x2244_66FF,
                fontScaleX1000: 1350,
                scaleFactorX100: 200
            ),
            locale: LocaleSnapshot(
                tag: "de-DE",
                language: "de",
                region: "DE",
                textDirection: .ltr,
                uses24hClock: true,
                timezone: "Europe/Berlin"
            )
        )
        let reg = SystemEnvHostRegistration(stubHost)
        let rc = reg.register(
            with: rt.api.pointee.register_host_ops!,
            unregister: rt.api.pointee.unregister_host_ops
        )
        XCTAssertGreaterThanOrEqual(rc, 0)
        defer { reg.unregister() }

        // Wire `NvHostCallbacks` on the live session straight into `SystemEnvHostRegistration.wireToDirect`.
        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == SystemEnvDirectConstants.serviceId else { return -2 } // NV_HOST_UNSUPPORTED
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 {
                    box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len))
                }
            }
            let st = SystemEnvHostRegistration.wireToDirect(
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
            if reply.bytes.count > outCap { return -1 } // NV_HOST_BUFFER_TOO_SMALL
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { raw in
                    _ = memcpy(outBuf, raw.baseAddress!, reply.bytes.count)
                }
            }
            return 0
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = SystemEnvClient(transport: router)

        // 1. Live sync calls through Rust RuntimeHostRouter -> NvHostCallbacks -> Swift wireToDirect.
        let gotTheme = try client.getTheme()
        XCTAssertEqual(gotTheme.colorScheme, .dark)
        XCTAssertEqual(gotTheme.accentRgba, 0x2244_66FF)
        XCTAssertEqual(gotTheme.fontScaleX1000, 1350)

        let gotLocale = try client.getLocale()
        XCTAssertEqual(gotLocale.tag, "de-DE")
        XCTAssertEqual(gotLocale.timezone, "Europe/Berlin")

        // 2. Seed retained event via `DirectEventHub` (`direct_event_emit`) BEFORE subscribing, then
        //    verify TWO independent subscribers both receive the retained snapshot and live updates.
        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        XCTAssertNotNil(sink.emit_fn)
        let seeded = RawThemeSnapshot(colorScheme: .dark, accentRgba: 0xAA11_22FF, fontScaleX1000: 1150, scaleFactorX100: 200)
        XCTAssertGreaterThanOrEqual(
            SystemEnvHostRegistration.emitThemeChanged(
                sink: sink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                snapshot: seeded
            ),
            0
        )

        let stream1 = client.themeChanged
        let stream2 = client.themeChanged
        let locStream = client.localeChanged

        let t1 = Task<[RawThemeSnapshot], Error> {
            var out: [RawThemeSnapshot] = []
            for try await ev in stream1 {
                out.append(ev.snapshot)
                if out.count == 2 { break }
            }
            return out
        }
        let t2 = Task<[RawThemeSnapshot], Error> {
            var out: [RawThemeSnapshot] = []
            for try await ev in stream2 {
                out.append(ev.snapshot)
                if out.count == 2 { break }
            }
            return out
        }
        let tLoc = Task<[LocaleSnapshot], Error> {
            var out: [LocaleSnapshot] = []
            for try await ev in locStream {
                out.append(ev.locale)
                if out.count == 1 { break }
            }
            return out
        }

        // Push a live theme update via DirectEventHub and a live locale update via `push_host_event`.
        let updated = RawThemeSnapshot(colorScheme: .light, contrast: .high, accentRgba: 0x3366_99FF, fontScaleX1000: 1400, scaleFactorX100: 300)
        XCTAssertGreaterThanOrEqual(
            SystemEnvHostRegistration.emitThemeChanged(
                sink: sink,
                target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                snapshot: updated
            ),
            0
        )

        let pushedLocale = LocaleSnapshot(tag: "es-ES", language: "es", region: "ES", textDirection: .ltr, uses24hClock: true, timezone: "Europe/Madrid")
        var lw = WireWriter()
        try SystemEnvLocaleChangedEvent(locale: pushedLocale).encodeWire(into: &lw)
        let pushRc: Int32 = lw.bytes.withUnsafeBufferPointer { buf in
            let slice = NvBufferSlice(ptr: buf.baseAddress, len: buf.count)
            return rt.api.pointee.push_host_event(
                handle,
                SystemEnvDirectConstants.serviceId,
                SystemEnvDirectConstants.eventLocaleChanged,
                slice
            )
        }
        XCTAssertEqual(pushRc, 0)

        let r1 = try await t1.value
        let r2 = try await t2.value
        let rLoc = try await tLoc.value

        XCTAssertEqual(r1.map(\.accentRgba), [0xAA11_22FF, 0x3366_99FF])
        XCTAssertEqual(r2.map(\.accentRgba), [0xAA11_22FF, 0x3366_99FF])
        XCTAssertEqual(rLoc, [pushedLocale])

        // 3. In-process client with optional event transport supports both direct host reads and live streams.
        let hybridClient = SystemEnvClient(provider: stubHost, events: router)
        XCTAssertEqual(try hybridClient.getTheme().accentRgba, 0x2244_66FF)
        let hybridStream = hybridClient.themeChanged
        var hybridFirst: UInt32?
        for try await ev in hybridStream {
            hybridFirst = ev.snapshot.accentRgba
            break
        }
        XCTAssertEqual(hybridFirst, 0x3366_99FF)

        // 4. Stress loop: concurrent subscribe/cancel tasks racing live DirectEventHub emits.
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<4 {
                group.addTask {
                    for _ in 0..<40 {
                        let s = client.themeChanged
                        let reader = Task {
                            for try await _ in s { break }
                        }
                        await Task.yield()
                        reader.cancel()
                        _ = await reader.result
                    }
                }
            }
            let emitFn = rt.api.pointee.direct_event_emit
            group.addTask {
                let taskSink = NvDirectEventSink(sink_ctx: nil, emit_fn: emitFn)
                for i in UInt16(0)..<60 {
                    let snap = RawThemeSnapshot(
                        colorScheme: (i % 2 == 0) ? .dark : .light,
                        accentRgba: 0x5566_77FF,
                        fontScaleX1000: 1000 + (i % 10) * 50,
                        scaleFactorX100: 200
                    )
                    _ = SystemEnvHostRegistration.emitThemeChanged(
                        sink: taskSink,
                        target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
                        snapshot: snap
                    )
                    await Task.yield()
                }
            }
        }

        // 5. Weak hub registry check: an uncancelled AsyncStream must not leak `NvRuntimeRouterTransport`.
        weak var weakRouter: NvRuntimeRouterTransport?
        var leakedStream: AsyncStream<NvRawHostEvent>?
        do {
            let tempRouter = NvRuntimeRouterTransport(api: rt.api, handle: handle)
            weakRouter = tempRouter
            leakedStream = tempRouter.events(serviceId: SystemEnvDirectConstants.serviceId)
        }
        XCTAssertNil(weakRouter, "_RouterEventHubRegistry must not retain NvRuntimeRouterTransport strongly")
        _ = leakedStream
    }
}
