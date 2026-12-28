import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class StubProvider: @unchecked Sendable {
    let tag: String
    init(_ tag: String) { self.tag = tag }
}

private final class StubTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] { [] }
    func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] { [] }
    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> { AsyncStream { $0.finish() } }
}

final class ServiceRegistryTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        NvServiceRegistry.shared.restoreDefaults()
    }

    func testLazyDefaultProviderAndExplicitOverride() {
        let svc: UInt32 = 0x7001
        let factoryCalls = NvLockedState(0)
        NvServiceRegistry.shared.registerDefaultProviderFactory(for: svc) {
            factoryCalls.withLock { $0 += 1 }
            return StubProvider("default")
        }
        // Lazy: factory has not run yet.
        XCTAssertEqual(factoryCalls.withLock { $0 }, 0)

        let p1 = NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self)
        let p2 = NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self)
        XCTAssertEqual(p1?.tag, "default")
        XCTAssertTrue(p1 === p2)
        XCTAssertEqual(factoryCalls.withLock { $0 }, 1)

        // Explicit override takes precedence, and unregisterProvider restores the default.
        let overrideP = StubProvider("override")
        NvServiceRegistry.shared.registerProvider(overrideP, for: svc)
        XCTAssertEqual(NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self)?.tag, "override")
        NvServiceRegistry.shared.unregisterProvider(for: svc)
        XCTAssertEqual(NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self)?.tag, "default")

        // clear() suppresses defaults until restoreDefaults().
        NvServiceRegistry.shared.clear()
        XCTAssertTrue(NvServiceRegistry.shared.isDefaultsCleared)
        XCTAssertNil(NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self))
        NvServiceRegistry.shared.restoreDefaults()
        XCTAssertEqual(NvServiceRegistry.shared.provider(for: svc, as: StubProvider.self)?.tag, "default")
    }

    func testClearDefaultTransportIfChecksIdentity() {
        let txA = StubTransport()
        let txB = StubTransport()
        NvServiceRegistry.shared.setDefaultTransport(txA)
        NvServiceRegistry.shared.clearDefaultTransportIf(txB)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txA)
        NvServiceRegistry.shared.clearDefaultTransportIf(txA)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
    }

    func testSetDefaultTransportReplacesAndReleasesPreviousOverride() {
        weak var weakFirst: StubTransport?
        do {
            let first = StubTransport()
            weakFirst = first
            NvServiceRegistry.shared.setDefaultTransport(first)
            XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === first)
            let second = StubTransport()
            NvServiceRegistry.shared.setDefaultTransport(second)
            XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === second)
        }
        // Replacing the explicit override must release the prior transport immediately (no leak).
        XCTAssertNil(weakFirst)
        NvServiceRegistry.shared.setDefaultTransport(nil)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
    }

    func testDefaultTransportStackNestedAndInterleavedLifecycles() {
        struct ValueTransport: NvServiceTransport {
            let tag: String
            func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] { [] }
            func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] { [] }
            func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> { AsyncStream { $0.finish() } }
        }

        let svc: UInt32 = 0x7009
        let fallbackHub = NvLocalEventHub()
        NvServiceRegistry.shared.registerEventTransport(fallbackHub, for: svc)

        // Nested: A + B, close B -> A active; close A -> nil (eventTransport falls back).
        let txA = StubTransport()
        let txB = StubTransport()
        let tokA = NvServiceRegistry.shared.pushSessionTransport(txA)
        let tokB = NvServiceRegistry.shared.pushSessionTransport(txB)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txB)
        XCTAssertTrue((NvServiceRegistry.shared.eventTransport(for: svc) as AnyObject?) === txB)

        NvServiceRegistry.shared.removeSessionTransport(token: tokB)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txA)
        XCTAssertTrue((NvServiceRegistry.shared.eventTransport(for: svc) as AnyObject?) === txA)

        NvServiceRegistry.shared.removeSessionTransport(token: tokA)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
        XCTAssertTrue((NvServiceRegistry.shared.eventTransport(for: svc) as AnyObject?) === fallbackHub)

        // Interleaved: A + B, close A -> B still active; close B -> nil.
        let tokA2 = NvServiceRegistry.shared.pushSessionTransport(txA)
        let tokB2 = NvServiceRegistry.shared.pushSessionTransport(txB)
        NvServiceRegistry.shared.removeSessionTransport(token: tokA2)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txB)
        NvServiceRegistry.shared.removeSessionTransport(token: tokB2)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())

        // Three-deep stack with middle removal and value-type (struct) transport support.
        let tok1 = NvServiceRegistry.shared.pushSessionTransport(ValueTransport(tag: "first"))
        let tok2 = NvServiceRegistry.shared.pushSessionTransport(ValueTransport(tag: "second"))
        let tok3 = NvServiceRegistry.shared.pushSessionTransport(ValueTransport(tag: "third"))
        NvServiceRegistry.shared.removeSessionTransport(token: tok2)
        XCTAssertEqual((NvServiceRegistry.shared.defaultTransport() as? ValueTransport)?.tag, "third")
        NvServiceRegistry.shared.removeSessionTransport(token: tok3)
        XCTAssertEqual((NvServiceRegistry.shared.defaultTransport() as? ValueTransport)?.tag, "first")

        // Explicit single-slot override takes precedence without dropping live sessions; clearing
        // the override reveals the underlying live session again.
        let explicit = StubTransport()
        NvServiceRegistry.shared.setDefaultTransport(explicit)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === explicit)
        NvServiceRegistry.shared.setDefaultTransport(nil)
        XCTAssertEqual((NvServiceRegistry.shared.defaultTransport() as? ValueTransport)?.tag, "first")

        NvServiceRegistry.shared.removeSessionTransport(token: tok1)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
    }

    func testReEntrantDeinitDoesNotDeadlock() {
        final class ReEntrantTransport: NvServiceTransport, @unchecked Sendable {
            let onDeinit: @Sendable () -> Void
            init(onDeinit: @escaping @Sendable () -> Void) { self.onDeinit = onDeinit }
            deinit { onDeinit() }
            func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] { [] }
            func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] { [] }
            func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> { AsyncStream { $0.finish() } }
        }

        let deinitCount = NvLockedState<Int>(0)
        let probe: @Sendable () -> Void = {
            _ = NvServiceRegistry.shared.defaultTransport()
            _ = NvServiceRegistry.shared.eventTransport(for: 0x7099)
            deinitCount.withLock { $0 += 1 }
        }

        // 1. Replacing explicit override triggers deinit outside the lock.
        NvServiceRegistry.shared.setDefaultTransport(ReEntrantTransport(onDeinit: probe))
        NvServiceRegistry.shared.setDefaultTransport(nil)
        XCTAssertEqual(deinitCount.withLock { $0 }, 1)

        // 2. Removing a session transport triggers deinit outside the lock.
        let tok = NvServiceRegistry.shared.pushSessionTransport(ReEntrantTransport(onDeinit: probe))
        NvServiceRegistry.shared.removeSessionTransport(token: tok)
        XCTAssertEqual(deinitCount.withLock { $0 }, 2)

        // 3. Clearing via clearDefaultTransportIf triggers deinit outside the lock.
        do {
            let tx = ReEntrantTransport(onDeinit: probe)
            _ = NvServiceRegistry.shared.pushSessionTransport(tx)
            NvServiceRegistry.shared.clearDefaultTransportIf(tx)
        }
        XCTAssertEqual(deinitCount.withLock { $0 }, 3)

        // 4. clear() releases both explicit override and session stack outside the lock.
        NvServiceRegistry.shared.setDefaultTransport(ReEntrantTransport(onDeinit: probe))
        _ = NvServiceRegistry.shared.pushSessionTransport(ReEntrantTransport(onDeinit: probe))
        NvServiceRegistry.shared.clear()
        XCTAssertEqual(deinitCount.withLock { $0 }, 5)
    }

    func testLocalEventHubRetainedReplayAndDirectSink() async {
        let hub = NvLocalEventHub()
        let sink = hub.directEventSink
        let bytes: [UInt8] = [1, 2, 3]
        let rc: Int32 = bytes.withUnsafeBufferPointer { buf in
            sink.emit_fn!(sink.sink_ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), 0x7002, 1, nvDirectEventFlagRetained, buf.baseAddress, buf.count)
        }
        XCTAssertEqual(rc, ModStatus.ok.rawValue)

        let stream = hub.events(serviceId: 0x7002)
        var got: [NvRawHostEvent] = []
        let task = Task<[NvRawHostEvent], Never> {
            var out: [NvRawHostEvent] = []
            for await ev in stream {
                out.append(ev)
                if out.count == 2 { break }
            }
            return out
        }
        hub.emit(serviceId: 0x7002, eventId: 1, flags: 0, payload: [4, 5])
        got = await task.value
        XCTAssertEqual(got.map(\.payload), [[1, 2, 3], [4, 5]])
    }

    func testDuplicateUnregisterIdempotencyAndConcurrentSessionStackAccess() async {
        let txA = StubTransport()
        let txB = StubTransport()
        let tokA = NvServiceRegistry.shared.pushSessionTransport(txA)
        let tokB = NvServiceRegistry.shared.pushSessionTransport(txB)

        // Duplicate and unknown token removals are idempotent and must not disturb live sessions.
        NvServiceRegistry.shared.removeSessionTransport(token: 0)
        NvServiceRegistry.shared.removeSessionTransport(token: 999_999)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txB)

        NvServiceRegistry.shared.removeSessionTransport(token: tokB)
        NvServiceRegistry.shared.removeSessionTransport(token: tokB)
        XCTAssertTrue((NvServiceRegistry.shared.defaultTransport() as AnyObject?) === txA)

        NvServiceRegistry.shared.removeSessionTransport(token: tokA)
        NvServiceRegistry.shared.removeSessionTransport(token: tokA)
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())

        // Concurrent push / read / remove stress across parallel tasks must remain race-free and
        // leave the stack empty once every task unregisters its tokens.
        let svc: UInt32 = 0x7055
        await withTaskGroup(of: Void.self) { group in
            for _ in 0..<8 {
                group.addTask {
                    var tokens: [UInt64] = []
                    for _ in 0..<64 {
                        let tok = NvServiceRegistry.shared.pushSessionTransport(StubTransport())
                        tokens.append(tok)
                        _ = NvServiceRegistry.shared.defaultTransport()
                        _ = NvServiceRegistry.shared.eventTransport(for: svc)
                    }
                    for tok in tokens.reversed() {
                        NvServiceRegistry.shared.removeSessionTransport(token: tok)
                        NvServiceRegistry.shared.removeSessionTransport(token: tok)
                    }
                }
            }
        }
        XCTAssertNil(NvServiceRegistry.shared.defaultTransport())
    }
}
