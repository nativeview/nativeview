import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

func assertStatus<Value>(
    _ expected: ModStatus,
    _ message: String = "",
    file: StaticString = #filePath,
    line: UInt = #line,
    _ body: () throws -> Value
) {
    XCTAssertThrowsError(try body(), message, file: file, line: line) { error in
        XCTAssertEqual(error as? DirectError, .status(expected.rawValue), message, file: file, line: line)
    }
}

/// Settings `URLSession` cannot keep are refused, never ignored.
final class RefusalTests: XCTestCase {
    private var engine: AppleUrlSessionEngine!

    override func setUp() { engine = AppleUrlSessionEngine() }
    override func tearDown() { engine.shutdown() }

    private func config(_ change: (inout HttpSessionConfig) -> Void) -> HttpSessionConfig {
        var config = SessionConfigBuilder.defaultSessionConfig()
        change(&config)
        return config
    }

    func testSessionsWithSettingsThatCannotBeKeptAreRefused() {
        for policy in [HttpSsrfPolicy.allowAll, .blockNonGlobal, .blockPrivate, .allowLoopback] {
            assertStatus(.unsupported, "\(policy)") {
                try engine.createSession(config: config { ($0.engine, $0.ssrfPolicy) = (.hardenedRust, policy) })
            }
        }
        let pin = [UInt8](repeating: 1, count: 32)
        let malformed: [(String, (inout HttpSessionConfig) -> Void)] = [
            ("short pin", { $0.tls.spkiSha256Pins = [HttpHostPin(host: "a.test", spkiSha256Pins: [[1, 2]])] }),
            ("no pins", { $0.tls.spkiSha256Pins = [HttpHostPin(host: "a.test", spkiSha256Pins: [])] }),
            ("no host", { $0.tls.spkiSha256Pins = [HttpHostPin(host: " . ", spkiSha256Pins: [pin])] }),
            ("wildcard", { $0.tls.spkiSha256Pins = [HttpHostPin(host: "*.a.test", spkiSha256Pins: [pin])] }),
            ("no authority", { $0.tls.extraCaPem = [Array("garbage".utf8)] }),
            ("empty authority", { $0.tls.extraCaPem = [[]] }),
            ("broken authority", {
                $0.tls.extraCaPem = [Array("-----BEGIN CERTIFICATE-----\n!!\n-----END CERTIFICATE-----\n".utf8)]
            }),
            ("unknown alias", { $0.tls.clientIdentity = .osKeystoreAlias("nativeview-no-such-identity") }),
            ("bad archive", { $0.tls.clientIdentity = .pkcs12(data: [1, 2, 3], passphrase: "") }),
            ("bad key", { $0.tls.clientIdentity = .pem(certPem: [1], keyPem: [2]) }),
            ("user agent", { $0.userAgent = "a\r\nB: c" }),
            ("blank background id", { $0.backgroundSessionId = " " }),
            ("proxy", { $0.proxy = .manual(url: "https://proxy.test", username: nil, password: nil, bypassHosts: []) }),
        ]
        for (name, change) in malformed {
            assertStatus(.invalidArg, name) { try engine.createSession(config: config(change)) }
        }
    }

    func testUrlsFollowTheRulesOfTheRustEngine() throws {
        func check(_ url: String, _ policy: HttpSchemePolicy = .httpAndHttps) throws { _ = try RequestRules.url(url, policy: policy) }
        for url in ["file:///etc/hosts", "ftp://a.test/", "nv://a", "javascript:alert(1)"] {
            assertStatus(.permissionDenied, url) { try check(url) }
        }
        for url in ["", "a.test/x", "http://", "http:/a.test", "http://u:p@a.test/", "http://u@a.test/",
                    "http://a.test\\@b.test/", "http://a.test/a b", "http://a.test:0/",
                    "http://a.test/" + String(repeating: "x", count: NvHttpPolicy.maxUrlBytes)] {
            assertStatus(.invalidArg, url) { try check(url) }
        }
        try check(" https://a.test/?q=user@b.test ")
        assertStatus(.permissionDenied) { try check("http://a.test/", .httpsOnly) }
        for host in ["localhost", "LOCALHOST", "127.0.0.1", "127.9.8.7", "[::1]", "[::ffff:127.0.0.1]"] {
            try check("http://\(host)/", .httpsOrLoopbackHttp)
        }
        for host in ["127.attacker.test", "127.0.0.1.nip.io", "128.0.0.1", "[::2]", "[::ffff:10.0.0.1]", "localhost.a.test"] {
            assertStatus(.permissionDenied, host) { try check("http://\(host)/", .httpsOrLoopbackHttp) }
        }
        assertStatus(.permissionDenied) {
            let next = URLRequest(url: URL(string: "http://127.attacker.test/")!)
            return try RequestRules.redirected(nil, to: next, status: 302, policy: .httpsOrLoopbackHttp)
        }
    }

    func testHeadersAreCompletedAndCheckedInOnePlace() throws {
        let session = config {
            $0.defaultHeaders = [HttpHeader(name: "Accept", value: "a"), HttpHeader(name: "X-Own", value: "session")]
            $0.userAgent = "agent"
            $0.tracePropagation = .w3cTraceContext
        }
        let own = [HttpHeader(name: "x-own", value: "1"), HttpHeader(name: "Host", value: "evil"),
                   HttpHeader(name: "content-length", value: "9")]
        let merged = try RequestRules.headers(own, config: session)
        XCTAssertEqual(merged.map(\.name), ["x-own", "Accept", "User-Agent", "traceparent"])
        let trace = try XCTUnwrap(merged.last?.value)
        XCTAssertNotNil(trace.wholeMatch(of: /00-[0-9a-f]{32}-[0-9a-f]{16}-01/), trace)
        for (name, value) in [("", "x"), ("a b", "x"), ("a:b", "x"), ("a(b", "x"), ("a", "x\ny"), ("a", "x\u{0}"), ("a", "\u{7f}")] {
            assertStatus(.invalidArg, name) { try RequestRules.headers([HttpHeader(name: name, value: value)], config: session) }
        }
        XCTAssertEqual(try RequestRules.method(.options), "OPTIONS")
        assertStatus(.invalidArg) { try RequestRules.method(.get, custom: "A B") }
    }

    func testAConnectLimitIsKeptByAnotherLimitOrRefused() async throws {
        func call(connect: UInt32, total: UInt32 = 0, read: UInt32 = 0) throws {
            let req = HttpRequest(url: "http://127.0.0.1:1/", timeoutMs: total, connectTimeoutMs: connect, readTimeoutMs: read)
            _ = try PreparedCall(req, config: SessionConfigBuilder.defaultSessionConfig()) { _ in .buffered }
        }
        try call(connect: 0)
        try call(connect: UInt32(NvHttpPolicy.defaultTimeoutMs))
        try call(connect: 5_000, total: 5_000)
        try call(connect: 5_000, read: 4_000)
        assertStatus(.unsupported) { try call(connect: 5_000) }
        assertStatus(.unsupported) { try call(connect: 5_000, total: 6_000) }
        do {
            _ = try await HttpClient(transport: engine).send(HttpRequest(url: "http://127.0.0.1:1/", connectTimeoutMs: 10))
            XCTFail("must be refused")
        } catch {
            XCTAssertEqual(error as? DirectError, .status(ModStatus.unsupported.rawValue))
        }
    }

    func testFileSlicesBeyondTheEndAreRefused() throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("slice-\(UUID().uuidString)")
        try Data(count: 10).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        func length(_ offset: UInt64, _ length: UInt64?) throws -> UInt64? {
            try BodyStreamFactory.prepare(source: .file(path: file.path, offset: offset, length: length), existingContentType: nil)
                .contentLength
        }
        XCTAssertEqual(try length(0, 10), 10)
        XCTAssertEqual(try length(4, nil), 6)
        XCTAssertEqual(try length(10, 0), 0)
        for (offset, count) in [(0, 11), (4, 7), (11, nil), (1, .max)] as [(UInt64, UInt64?)] {
            assertStatus(.invalidArg) { try length(offset, count) }
        }
        assertStatus(.ioError) {
            try BodyStreamFactory.prepare(source: .file(path: "/tmp", offset: 0, length: nil), existingContentType: nil)
        }
    }

    func testBackgroundTransfersTheSystemWouldCarryOutDifferentlyAreRefused() throws {
        func start(
            _ options: BackgroundTransferOptions = BackgroundTransferOptions(),
            headers: [HttpHeader] = [],
            _ change: (inout HttpSessionConfig) -> Void = { _ in }
        ) throws {
            var session = config(change)
            if session.cookies.mode == .ephemeral { session.cookies.mode = .disabled }
            _ = try TransferPlan(
                id: nil, mode: .background(options), constraints: nil, timeoutMs: 0, headers: headers, isUpload: false,
                config: session
            )
        }
        let identified: (inout HttpSessionConfig) -> Void = { $0.backgroundSessionId = "id" }
        try start(BackgroundTransferOptions(), identified)
        try start { identified(&$0); $0.cookies = HttpCookieConfig(mode: .sharedWithWebView) }
        assertStatus(.unsupported, "without an identifier") { try start() }
        assertStatus(.unsupported, "charging") { try start(BackgroundTransferOptions(requiresCharging: true), identified) }
        assertStatus(.unsupported, "cookie") { try start(headers: [HttpHeader(name: "Cookie", value: "a=b")], identified) }
        assertStatus(.unsupported, "own cookies") {
            try start { identified(&$0); $0.cookies = HttpCookieConfig(mode: .persistent, storagePath: "/tmp/jar") }
        }
        assertStatus(.unsupported, "no redirects") { try start { identified(&$0); $0.redirectPolicy = .manual } }
        let metered = try TransferPlan(
            id: nil, mode: .background(BackgroundTransferOptions(requiresUnmetered: true)), constraints: nil, timeoutMs: 0,
            headers: [], isUpload: true, config: config { identified(&$0); $0.cookies.mode = .disabled }
        ).request(url: "https://a.test/", method: .get, config: config(identified))
        XCTAssertFalse(metered.allowsCellularAccess)
        XCTAssertFalse(metered.allowsExpensiveNetworkAccess)
        XCTAssertTrue(metered.allowsConstrainedNetworkAccess)
    }
}
