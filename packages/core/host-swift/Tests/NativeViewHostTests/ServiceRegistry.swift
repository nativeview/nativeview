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
}
