import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

/// Behaviour the Rust engine defines for every platform.
final class ConformanceTests: XCTestCase {
    private func proxy(_ url: String, user: String? = nil, bypass: [String] = []) -> HttpProxyConfig {
        .manual(url: url, username: user, password: user.map { _ in "secret" }, bypassHosts: bypass)
    }

    func testProxyAddressesParseLikeTheRustEngine() throws {
        let http = try XCTUnwrap(ManualProxy(proxy("http://us%40er:p%3Aw@proxy.test")))
        XCTAssertEqual([http.host, "\(http.port)", http.user, http.password], ["proxy.test", "80", "us@er", "p:w"])
        XCTAssertEqual(try ManualProxy(proxy("proxy.test:3128"))?.port, 3128)
        XCTAssertEqual(try ManualProxy(proxy("socks5h://proxy.test"))?.port, 1080)
        let explicit = try XCTUnwrap(ManualProxy(proxy("http://a:b@proxy.test", user: "own")))
        XCTAssertEqual([explicit.user, explicit.password], ["own", "secret"])
        for bad in ["https://proxy.test", "ftp://proxy.test", "http://", ""] {
            XCTAssertThrowsError(try ManualProxy(proxy(bad)), bad)
        }
        XCTAssertNil(try ManualProxy(.direct))
        XCTAssertEqual(try ManualProxy.exceptions(for: ".example.test"), ["example.test", "*.example.test"])
        XCTAssertEqual(try ManualProxy.exceptions(for: "10.0.0.0/8"), ["10.0.0.0/8"])
        XCTAssertEqual(try ManualProxy.exceptions(for: "[fd00::1]"), ["fd00::1"])
        XCTAssertThrowsError(try ManualProxy.exceptions(for: "example.test:8443"))
    }

    func testOnlyHostsThatAreNotBypassedReachTheProxy() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        func reaches(_ url: String, through config: HttpProxyConfig) async throws -> Bool {
            var session = SessionConfigBuilder.defaultSessionConfig()
            session.proxy = config
            let id = try client.createSession(session)
            defer { try? client.closeSession(id) }
            let request = HttpRequest(method: .get, url: url, timeoutMs: 5_000)
            return (try? await client.sendWithSession(sessionId: id, req: request)) != nil
        }

        let proxied = proxy(server.baseURL, bypass: ["direct.test"])
        let viaProxy = try await reaches("http://api.example.test/", through: proxied)
        XCTAssertTrue(viaProxy, "only the proxy can answer for this name")
        for host in ["direct.test", "a.direct.test"] {
            let answered = try await reaches("http://\(host)/", through: proxied)
            XCTAssertFalse(answered, "\(host) is not sent to the proxy")
        }
        let everything = proxy(server.baseURL, bypass: ["*"])
        let bypassed = try await reaches("http://api.example.test/", through: everything)
        XCTAssertFalse(bypassed)
        let unreachable = proxy("http://127.0.0.1:1")
        for host in ["127.0.0.1", "localhost"] {
            let answered = try await reaches("http://\(host):\(server.port)/", through: unreachable)
            XCTAssertTrue(answered, "\(host) is reached without the proxy")
        }
    }

    func testRedirectLimitOfZeroAndMissingUploadFilesFail() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let id = try client.createSession(SessionConfigBuilder.defaultSessionConfig())
        let redirected = HttpRequest(
            method: .get, url: "\(server.baseURL)/redirect-cross-origin", timeoutMs: 5_000,
            followRedirects: true, redirectPolicyOverride: .follow(maxHops: 0)
        )
        let missing = HttpRequest(
            method: .post, url: "\(server.baseURL)/upload",
            timeoutMs: 5_000, bodySource: .file(path: "/nonexistent/file", offset: 0, length: nil)
        )
        for request in [redirected, missing] {
            do {
                _ = try await client.sendWithSession(sessionId: id, req: request)
                XCTFail("must fail: \(request.url)")
            } catch let err as DirectError {
                XCTAssertEqual(err, .status(ModStatus.ioError.rawValue), request.url)
            }
        }
    }

    /// Data arrives on the session's queue. A grant that did not wait for it could overtake a chunk or
    /// resume the task before the delegate suspends it, which would stall the stream.
    func testGrantsTakeEffectOnTheQueueThatDeliversData() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let received = NvLockedState(0)
        let collector = Task {
            for try await part in client.streamChunk { received.withLock { $0 += part.chunk.count } }
        }
        defer { collector.cancel() }
        func wait(for count: Int) async throws {
            for _ in 0..<500 where received.withLock({ $0 }) < count {
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertEqual(received.withLock { $0 }, count)
        }
        try await Task.sleep(nanoseconds: 30_000_000)
        let request = HttpRequest(url: "\(server.baseURL)/download")
        let stream = try client.openStream(sessionId: 0, req: request, initialReadCredits: 1)
        try await wait(for: 1)

        let queue = try engine.lookupSession(0).delegateQueue
        queue.isSuspended = true
        try client.grantReadCredits(streamId: stream, additionalBytes: 1)
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertEqual(received.withLock { $0 }, 1)
        queue.isSuspended = false
        try await wait(for: 2)
        try client.cancelStream(stream)
    }
}
