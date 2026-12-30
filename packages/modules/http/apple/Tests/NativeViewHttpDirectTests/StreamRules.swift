import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

final class StreamRulesTests: XCTestCase {
    private var server: TestLoopbackServer!
    private var engine: AppleUrlSessionEngine!
    private var client: HttpClient { HttpClient(transport: engine) }
    private let events = NvLockedState<[(id: UInt64, what: String, bytes: [UInt8])]>([])
    private var tasks: [Task<Void, Error>] = []

    override func setUpWithError() throws {
        server = try TestLoopbackServer()
        engine = AppleUrlSessionEngine()
        // One raw stream, because the order between chunks and ends matters.
        let raw = engine.events(serviceId: HttpDirectConstants.serviceId)
        tasks = [Task { [events] in
            for await event in raw {
                var reader = WireReader(event.payload)
                switch event.eventId {
                case HttpDirectConstants.eventStreamChunk:
                    let chunk = try HttpStreamChunkEvent.decodeWire(from: &reader)
                    events.withLock { $0.append((chunk.streamId, chunk.eof ? "eof" : "chunk", chunk.chunk)) }
                case HttpDirectConstants.eventStreamClosed:
                    let end = try HttpStreamClosedEvent.decodeWire(from: &reader)
                    events.withLock { $0.append((end.streamId, "\(end.status)", [])) }
                default: break
                }
            }
        }]
    }

    override func tearDown() {
        engine.shutdown()
        tasks.forEach { $0.cancel() }
        server.stop()
    }

    private func received(_ id: UInt64) -> [UInt8] { events.withLockUnchecked { $0.filter { $0.id == id }.flatMap(\.bytes) } }

    private func closed(_ id: UInt64) async throws -> String {
        try await eventually { self.events.withLockUnchecked { $0.last { $0.id == id && !["chunk", "eof"].contains($0.what) }?.what } }
    }

    func testAStreamEndsAtItsSizeLimit() async throws {
        let total = server.downloadableData.count
        for (limit, status) in [(0, "ok"), (total, "ok"), (total - 1, "ioError"), (1000, "ioError")] {
            let id = try client.openStream(
                sessionId: 0,
                req: HttpRequest(url: server.baseURL + "/download", maxResponseBytes: UInt32(limit)),
                initialReadCredits: UInt32(2 * total)
            )
            let end = try await closed(id)
            XCTAssertEqual(end, status, "\(limit)")
            let expected = limit == 0 ? total : limit
            XCTAssertEqual(received(id), Array(server.downloadableData.prefix(expected)), "\(limit)")
        }
        // The part that fits waits for credits like any other.
        let id = try client.openStream(
            sessionId: 0, req: HttpRequest(url: server.baseURL + "/download", maxResponseBytes: 10), initialReadCredits: 4
        )
        _ = try await eventually { self.received(id).count == 4 ? true : nil }
        try client.grantReadCredits(streamId: id, additionalBytes: 100)
        let end = try await closed(id)
        XCTAssertEqual(end, "ioError")
        XCTAssertEqual(received(id).count, 10)
    }

    /// Closing a session used to end its streams on the caller's thread, overtaking chunks.
    func testNothingFollowsTheEndOfAStream() async throws {
        for _ in 0..<10 {
            let session = try client.createSession(SessionConfigBuilder.defaultSessionConfig())
            let ids = try (0..<4).map { _ in
                try client.openStream(
                    sessionId: session, req: HttpRequest(url: server.baseURL + "/slow-stream"), initialReadCredits: 1 << 20
                )
            }
            _ = try await eventually { self.received(ids[0]).isEmpty ? nil : true }
            try client.closeSession(session)
            for id in ids {
                let end = try await closed(id)
                XCTAssertEqual(end, "cancelled")
            }
        }
        let all = events.withLockUnchecked { $0 }
        for id in Set(all.map(\.id)) {
            let own = all.filter { $0.id == id }.map(\.what)
            XCTAssertEqual(own.filter { $0 == "cancelled" }.count, 1)
            XCTAssertEqual(own.last, "cancelled")
        }
    }

    func testClosingASessionEmitsOnTheQueueThatDeliversData() async throws {
        let session = try client.createSession(SessionConfigBuilder.defaultSessionConfig())
        let queue = try engine.lookupSession(session).delegateQueue
        let id = try client.openStream(sessionId: session, req: HttpRequest(url: server.baseURL + "/stream"), initialReadCredits: 1)
        _ = try await eventually { self.received(id).count == 1 ? true : nil }
        queue.isSuspended = true
        try client.closeSession(session)
        try await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertFalse(events.withLockUnchecked { $0.contains { $0.what == "cancelled" } })
        queue.isSuspended = false
        let end = try await closed(id)
        XCTAssertEqual(end, "cancelled")
    }

    func testAProducerWaitsForRoom() async throws {
        let channel = PushUploadChannel()
        let done = NvLockedState<[(Int, Bool)]>([])
        func write(_ index: Int, _ bytes: Int, eof: Bool = false) {
            channel.write([UInt8](repeating: UInt8(index), count: bytes), eof: eof) { result in
                let succeeded = if case .success = result { true } else { false }
                done.withLock { $0.append((index, succeeded)) }
            }
        }
        // Nobody reads yet: the pipe takes one chunk, the queue holds the limit, and the rest waits.
        for index in 0..<8 { write(index, 128 * 1024) }
        write(8, 1, eof: true)
        write(9, 1)
        try await Task.sleep(nanoseconds: 100_000_000)
        let early = done.withLockUnchecked { $0 }
        XCTAssertEqual(early.filter(\.1).map(\.0), [0, 1, 2], "about 256 KiB may wait")
        XCTAssertEqual(early.filter { !$0.1 }.map(\.0), [9], "nothing follows the end")

        let input = UncheckedInput(channel.inputStream)
        let content = await Task.detached { input.readAll() }.value
        XCTAssertEqual(content.count, 8 * 128 * 1024 + 1)
        XCTAssertEqual(content, content.sorted(), "in the order they were written")
        XCTAssertEqual(done.withLockUnchecked { $0.filter(\.1).map(\.0) }, Array(0...8))

        let abandoned = PushUploadChannel()
        let failed = expectation(description: "a waiting producer is told")
        for index in 0..<8 {
            abandoned.write([UInt8](repeating: 0, count: 128 * 1024), eof: false) { result in
                if index == 7, case .failure(let error) = result {
                    XCTAssertEqual(error, .status(ModStatus.cancelled.rawValue))
                    failed.fulfill()
                }
            }
        }
        abandoned.cancel()
        await fulfillment(of: [failed], timeout: 5)
    }

    func testQueuesTakeWithoutMovingMemory() {
        var pending = PendingBytes()
        let content = (0..<200_000).map { UInt8(truncatingIfNeeded: $0 &* 7) }
        for start in stride(from: 0, to: content.count, by: 997) {
            pending.append(Data(content)[start..<min(start + 997, content.count)])
        }
        pending.append(Data())
        XCTAssertEqual(pending.count, content.count)
        var taken: [UInt8] = []
        for limit in [0, 1, 996, 997, 998, 5_000] as [UInt64] { taken += pending.take(limit) }
        XCTAssertEqual(taken.count, 7_992)
        while !pending.isEmpty { taken += pending.take(3_001) }
        XCTAssertEqual(taken, content)
        XCTAssertEqual(pending.take(5), [])

        // 64 MiB in grants of 64 bytes: quadratic work would take minutes.
        pending.append(Data(count: 64 << 20))
        let started = Date()
        for _ in 0..<100_000 { _ = pending.take(64) }
        XCTAssertLessThan(Date().timeIntervalSince(started), 5)

        var fifo = Fifo<Int>()
        var expected = 0
        for value in 0..<1000 {
            fifo.append(value)
            if value % 3 != 0 {
                XCTAssertEqual(fifo.popFirst(), expected)
                expected += 1
            }
        }
        XCTAssertEqual(fifo.count, 1000 - expected)
        XCTAssertEqual(fifo.removeAll(), Array(expected..<1000))
        XCTAssertNil(fifo.popFirst())
    }

    func testRequestsKeepCredentialsWithinTheirOrigin() async throws {
        let headers = [HttpHeader(name: "Authorization", value: "Bearer x"), HttpHeader(name: "If-None-Match", value: "\"a\"")]
        func send(_ path: String) async throws {
            _ = try await client.send(HttpRequest(
                url: server.baseURL + path, headers: headers, timeoutMs: 5_000, followRedirects: true
            ))
        }
        try await send("/hops/1")
        XCTAssertEqual(server.requests(to: "/hops/0").first?.headers["authorization"], "Bearer x", "the origin stays the same")
        XCTAssertEqual(server.requests(to: "/download").first?.headers["if-none-match"], "\"a\"")
        try await send("/redirect-cross-origin")
        let other = try XCTUnwrap(server.requests(to: "/redirect-target").first)
        XCTAssertNil(other.headers["authorization"])
        XCTAssertNil(other.headers["if-none-match"])

        let current = URLRequest(url: URL(string: "http://a.test/")!)
        for name in ["Authorization", "Cookie", "Proxy-Authorization", "Range", "If-Range", "If-None-Match",
                     "If-Modified-Since", "If-Match", "If-Unmodified-Since"] {
            for (target, value) in [("http://b.test/", nil), ("https://a.test/", nil), ("http://a.test/b", "1")] {
                var next = URLRequest(url: URL(string: target)!)
                next.setValue("1", forHTTPHeaderField: name)
                next.setValue("1", forHTTPHeaderField: "X-Plain")
                let followed = try RequestRules.redirected(current, to: next, status: 302, policy: .httpAndHttps)
                XCTAssertEqual(followed.value(forHTTPHeaderField: name), value, "\(name) to \(target)")
                XCTAssertEqual(followed.value(forHTTPHeaderField: "X-Plain"), "1")
            }
        }
    }

    func testARedirectThatDropsTheBodyDropsItsHeaders() async throws {
        let entity = ["content-type", "content-encoding", "content-language", "content-location"]
        let headers = (entity + ["x-plain"]).map { HttpHeader(name: $0, value: "v") }
        let cases: [(HttpMethod, Int, String)] = [
            (.post, 301, "GET"), (.post, 302, "GET"), (.post, 303, "GET"), (.put, 303, "GET"), (.head, 303, "HEAD"),
            (.post, 307, "POST"), (.put, 308, "PUT"),
        ]
        for (method, status, followedBy) in cases {
            let body: [UInt8] = method == .head ? [] : Array("data".utf8)
            _ = try await client.send(HttpRequest(
                method: method, url: server.baseURL + "/redirect/\(status)", headers: headers, body: body,
                timeoutMs: 5_000, followRedirects: true
            ))
            let last = try XCTUnwrap(server.requests(to: "/download").last)
            let keepsBody = status >= 307
            XCTAssertEqual(last.method, followedBy, "\(status)")
            XCTAssertEqual(last.bodyLength, keepsBody ? 4 : 0, "\(status)")
            for name in entity {
                XCTAssertEqual(last.headers[name], keepsBody ? "v" : nil, "\(name) after \(method) \(status)")
            }
            XCTAssertEqual(last.headers["x-plain"], "v")
        }
    }

    func testStatusesMeanTheSameAsInTheRustEngine() async throws {
        func status(_ path: String, _ change: (inout HttpRequest) -> Void = { _ in }) async -> ModStatus {
            var request = HttpRequest(url: server.baseURL + path, timeoutMs: 5_000)
            change(&request)
            do {
                _ = try await client.send(request)
                return .ok
            } catch {
                return (error as? DirectError).map { ModStatus.fromCode($0.statusCode) } ?? .internalError
            }
        }
        let miss = await status("/cacheable") { $0.cachePolicyOverride = .returnCacheDontLoad }
        XCTAssertEqual(miss, .unsupported)
        let garbage = await status("/not-gzip")
        XCTAssertEqual(garbage, .codec)
        var disabled = SessionConfigBuilder.defaultSessionConfig()
        disabled.cookies.mode = .disabled
        let session = try client.createSession(disabled)
        assertStatus(.unsupported) {
            try client.setCookie(sessionId: session, url: server.baseURL, cookie: HttpCookie(name: "a", value: "b"))
        }
        for code in [NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasBadDate, NSURLErrorSecureConnectionFailed,
                     NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorServerCertificateNotYetValid,
                     NSURLErrorClientCertificateRejected, NSURLErrorClientCertificateRequired] {
            XCTAssertEqual(SessionDelegateBridge.status(of: URLError(URLError.Code(rawValue: code)), .useProtocol), .ioError, "\(code)")
        }
    }

    func testARequestIdBelongsToOneRequest() {
        let results = NvLockedState<[UInt64: ModStatus]>([:])
        let first = expectation(description: "the first is cancelled")
        let request = HttpRequest(url: server.baseURL + "/slow-stream", timeoutMs: 5_000)
        engine.send(requestId: 1, req: request) { result in
            if case .failure(let error) = result { results.withLock { $0[1] = .fromCode(error.statusCode) } }
            first.fulfill()
        }
        // Beacons take no id a caller might use.
        XCTAssertEqual(try client.sendBeacon(sessionId: 0, req: HttpRequest(url: server.baseURL + "/beacon")), true)
        engine.send(requestId: 1, req: request) { result in
            if case .failure(let error) = result { results.withLock { $0[2] = .fromCode(error.statusCode) } }
        }
        XCTAssertEqual(results.value, [2: .invalidArg])
        engine.cancelRequest(requestId: 1)
        wait(for: [first], timeout: 5)
        XCTAssertEqual(results.value[1], .cancelled)
    }
}

private struct UncheckedInput: @unchecked Sendable {
    let stream: InputStream
    init(_ stream: InputStream) { self.stream = stream }

    func readAll() -> [UInt8] {
        stream.open()
        defer { stream.close() }
        var all: [UInt8] = []
        var buffer = [UInt8](repeating: 0, count: 64 * 1024)
        while true {
            let count = stream.read(&buffer, maxLength: buffer.count)
            guard count > 0 else { return all }
            all += buffer[..<count]
        }
    }
}
