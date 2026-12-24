import Foundation
import NativeViewHost
import NativeViewHttpDirect
import XCTest

// The module guide shows these regions, so they compile and run here.

// #region quickstart
func loadProfile(_ http: HttpClient, url: String) async throws -> String {
    let response = try await http.send(
        HttpRequest(
            url: url,
            headers: [HttpHeader(name: "Accept", value: "application/json")],
            timeoutMs: 5_000,
            followRedirects: true
        )
    )
    return String(decoding: response.body, as: UTF8.self)
}
// #endregion quickstart

// #region read-stream
func readLog(_ http: HttpClient, url: String, show: @escaping @Sendable ([UInt8]) -> Void) async throws {
    // Subscribe before opening, so that nothing is missed.
    let parts = http.streamChunk
    let ends = http.streamClosed
    let window: UInt32 = 64 * 1024
    let stream = try http.openStream(sessionId: 0, req: HttpRequest(url: url), initialReadCredits: window)

    try await withThrowingTaskGroup(of: Void.self) { group in
        group.addTask {
            for try await part in parts where part.streamId == stream {
                show(part.chunk)
                if part.eof { return }
                try http.grantReadCredits(streamId: stream, additionalBytes: UInt32(part.chunk.count))
            }
        }
        group.addTask {
            for try await end in ends where end.streamId == stream {
                if end.status != .ok { throw DirectError.status(end.status.rawValue) }
                return
            }
        }
        defer { try? http.cancelStream(stream) }
        // Leaves at the first error, which cancels the other task.
        while try await group.next() != nil {}
    }
}
// #endregion read-stream

// #region push-body
func sendNotes(_ http: HttpClient, url: String, notes: [String]) async throws {
    let request = HttpRequest(method: .post, url: url, bodySource: .stream)
    let stream = try http.openStream(sessionId: 0, req: request, initialReadCredits: 64 * 1024)
    for note in notes {
        // Returns once there is room for more, so a slow connection slows the loop down.
        try await http.writeStreamChunk(streamId: stream, data: note, eof: false)
    }
    try await http.writeStreamChunk(streamId: stream, data: "", eof: true)
}
// #endregion push-body

// #region download
struct MapDownload {
    let http: HttpClient
    let session: UInt64

    func start(url: String, path: String) throws -> String {
        try http.startDownload(
            sessionId: session,
            req: DownloadRequest(url: url, destPath: path, conflictPolicy: .failIfExists, mode: .foreground)
        )
    }

    func watch(_ id: String, show: (TransferProgress) -> Void) async throws {
        for try await event in http.transferProgress where event.progress.transferId == id {
            show(event.progress)
        }
    }

    /// Returns what `resume` needs; keep it for as long as the pause lasts.
    func pause(_ id: String) async throws -> [UInt8]? {
        try await http.pauseTransfer(id)
    }

    func resume(_ id: String, token: [UInt8]) throws -> String {
        try http.resumeTransfer(
            sessionId: session,
            req: ResumeTransferRequest(
                transferId: id, resumeToken: token, conflictPolicy: .failIfExists, mode: .foreground
            )
        )
    }
}
// #endregion download

// #region session
func accountSession() -> HttpSessionConfig {
    HttpSessionConfig(
        engine: .platform,
        schemePolicy: .httpsOnly,
        tls: HttpTlsConfig(minVersion: .tls12, maxVersion: .tls13),
        proxy: .system,
        cache: HttpCacheConfig(policy: .useProtocol, memoryCapacityBytes: 4 * 1024 * 1024),
        cookies: HttpCookieConfig(mode: .ephemeral),
        constraints: HttpNetworkConstraints(
            allowsCellular: true, allowsExpensive: true, allowsConstrained: true
        ),
        redirectPolicy: .follow(maxHops: 5),
        defaultHeaders: [HttpHeader(name: "Accept-Language", value: "en")]
    )
}

func signOut(_ http: HttpClient, session: UInt64) throws {
    // Cancels what is running and forgets the session's cookies and cache.
    try http.closeSession(session)
}
// #endregion session

// #region background-events
/// Call this from `application(_:handleEventsForBackgroundURLSession:completionHandler:)`.
func transfersEnded(_ engine: AppleUrlSessionEngine, identifier: String, done: @escaping @Sendable () -> Void) {
    engine.handleEventsForBackgroundURLSession(identifier: identifier, completionHandler: done)
}

/// Returns the transfers that have ended and forgets them.
func collectResults(_ http: HttpClient, session: UInt64, backgroundSessionId: String) throws -> [TransferInfo] {
    let ended = try http.listTransfers(session).filter { $0.state == .completed || $0.state == .failed }
    // Store what you need from `ended` before this call.
    try http.ackBackgroundSession(backgroundSessionId)
    return ended
}
// #endregion background-events

final class GuideTests: XCTestCase {
    private var server: TestLoopbackServer!
    private var engine: AppleUrlSessionEngine!
    private var http: HttpClient { HttpClient(transport: engine) }

    override func setUpWithError() throws {
        server = try TestLoopbackServer()
        engine = AppleUrlSessionEngine()
    }

    override func tearDown() {
        engine.shutdown()
        server.stop()
    }

    func testRequestsAndStreams() async throws {
        let profile = try await loadProfile(http, url: "\(server.baseURL)/keepalive")
        XCTAssertTrue(profile.hasPrefix("ok-GET-"), profile)

        let log = NvLockedState<[UInt8]>([])
        try await readLog(http, url: "\(server.baseURL)/stream") { part in log.withLock { $0 += part } }
        XCTAssertEqual(log.withLock { $0 }, (0..<64 * 1024).map { UInt8($0 & 0xFF) })
        do {
            try await readLog(http, url: "http://127.0.0.1:1/") { _ in }
            XCTFail("the connection is refused")
        } catch {
            XCTAssertEqual(error as? DirectError, .status(ModStatus.ioError.rawValue))
        }

        let parts = http.streamChunk
        try await sendNotes(http, url: "\(server.baseURL)/echo", notes: ["one ", "two ", "three"])
        var echoed: [UInt8] = []
        for try await part in parts {
            echoed += part.chunk
            if part.eof { break }
        }
        XCTAssertEqual(String(decoding: echoed, as: UTF8.self), "one two three")
    }

    func testResultsOfBackgroundTransfersAreCollectedOnce() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("guide-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let engine = AppleUrlSessionEngine(stateDirectory: root.appendingPathComponent("state"))
        defer { engine.shutdown() }
        let http = HttpClient(transport: engine)
        let identifier = "com.nativeview.http.guide.\(UUID().uuidString)"
        var config = accountSession()
        (config.schemePolicy, config.proxy) = (.httpAndHttps, .direct)
        (config.cookies.mode, config.backgroundSessionId) = (.disabled, identifier)
        let session = try http.createSession(config)
        defer { try? http.closeSession(session) }
        let states = http.transferState
        let request = DownloadRequest(
            url: "\(server.baseURL)/download", destPath: root.appendingPathComponent("file").path,
            mode: .background(BackgroundTransferOptions())
        )
        let id = try http.startDownload(sessionId: session, req: request)
        for try await event in states where event.event.transferId == id && event.event.state == .completed { break }
        let done = expectation(description: "the system hears that the app is done")
        transfersEnded(engine, identifier: identifier) { done.fulfill() }
        XCTAssertEqual(try collectResults(http, session: session, backgroundSessionId: identifier).map(\.transferId), [id])
        await fulfillment(of: [done], timeout: 5)
        XCTAssertEqual(try http.listTransfers(session), [])
    }

    func testADownloadPausesAndResumes() async throws {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("guide-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: path) }
        var config = accountSession()
        config.schemePolicy = .httpAndHttps
        config.proxy = .direct
        let download = MapDownload(http: http, session: try http.createSession(config))
        let states = http.transferState
        let started = expectation(description: "bytes arrive")
        started.assertForOverFulfill = false
        let id = try download.start(url: "\(server.baseURL)/download-throttled", path: path.path)
        let watcher = Task {
            try await download.watch(id) { if $0.bytesTransferred >= 16_384 { started.fulfill() } }
        }
        await fulfillment(of: [started], timeout: 10)
        watcher.cancel()
        let paused = try await download.pause(id)
        let token = try XCTUnwrap(paused)
        XCTAssertFalse(FileManager.default.fileExists(atPath: path.path))
        let resumed = try download.resume(id, token: token)
        for try await event in states where event.event.transferId == resumed && event.event.state == .completed {
            break
        }
        XCTAssertEqual(Array(try Data(contentsOf: path)), server.downloadableData)
        try signOut(http, session: download.session)
        XCTAssertThrowsError(try http.listTransfers(download.session))
    }
}
