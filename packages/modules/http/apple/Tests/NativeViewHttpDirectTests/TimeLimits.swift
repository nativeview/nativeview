import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

final class TimeLimitsTests: XCTestCase {
    func testOnlyBufferedRequestsHaveADefaultTotalLimit() {
        let standard = TimeInterval(NvHttpPolicy.defaultTimeoutMs) / 1000

        let buffered = TimeLimits(timeoutMs: 0, kind: .buffered)
        XCTAssertEqual(buffered.total, standard)

        let stream = TimeLimits(timeoutMs: 0, kind: .stream(pushed: false))
        XCTAssertNil(stream.total)
        XCTAssertEqual(stream.head, standard)
        XCTAssertEqual(stream.idle, TimeLimits.unlimited)
        XCTAssertTrue(stream.headStartsNow)
        XCTAssertFalse(TimeLimits(timeoutMs: 0, kind: .stream(pushed: true)).headStartsNow)

        let transfer = TimeLimits(timeoutMs: 0, kind: .transfer)
        XCTAssertNil(transfer.total)
        XCTAssertEqual(transfer.idle, TimeLimits.transferIdle)

        for kind in [TimeLimitKind.buffered, .stream(pushed: false), .transfer] {
            XCTAssertEqual(TimeLimits(timeoutMs: 250, kind: kind).total, 0.25)
            XCTAssertEqual(TimeLimits(timeoutMs: 0, readTimeoutMs: 100, kind: kind).idle, 0.1)
        }
    }

    func testAnExplicitLimitEndsAStreamAsTimedOutEvenWhileDataArrives() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let closed = Task {
            for try await event in client.streamClosed { return event.status }
            return ModStatus.internalError
        }
        try await Task.sleep(nanoseconds: 30_000_000)
        let started = Date()
        _ = try client.openStream(
            sessionId: 0,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/slow-stream", timeoutMs: 300),
            initialReadCredits: 1 << 20
        )
        let status = try await closed.value
        XCTAssertEqual(status, .ioError)
        XCTAssertLessThan(Date().timeIntervalSince(started), 2)
    }
}
