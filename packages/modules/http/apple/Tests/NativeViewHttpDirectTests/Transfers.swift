import CryptoKit
import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

/// An engine, a server, a directory, and what the engine reported.
final class TransferBench: @unchecked Sendable {
    let server: TestLoopbackServer
    let engine: AppleUrlSessionEngine
    let directory: URL
    let client: HttpClient
    private let events = NvLockedState<[TransferStateEvent]>([])
    private let progress = NvLockedState<[TransferProgress]>([])
    private var tasks: [Task<Void, Error>] = []

    init(server: TestLoopbackServer? = nil, directory: URL? = nil) throws {
        self.server = try server ?? TestLoopbackServer()
        self.directory = directory
            ?? FileManager.default.temporaryDirectory.appendingPathComponent("nv-http-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: self.directory, withIntermediateDirectories: true)
        engine = AppleUrlSessionEngine(stateDirectory: self.directory.appendingPathComponent("state"))
        client = HttpClient(transport: engine)
        // The streams exist from here on, so nothing is missed before a task reads them.
        let (states, moves) = (client.transferState, client.transferProgress)
        tasks = [
            Task { [events] in for try await event in states { events.withLock { $0.append(event.event) } } },
            Task { [progress] in for try await event in moves { progress.withLock { $0.append(event.progress) } } },
        ]
    }

    func close() {
        engine.shutdown()
        tasks.forEach { $0.cancel() }
        server.stop()
        try? FileManager.default.removeItem(at: directory)
    }

    func file(_ name: String) -> String { directory.appendingPathComponent(name).path }

    func content(_ name: String) -> [UInt8]? { (try? Data(contentsOf: URL(fileURLWithPath: file(name)))).map(Array.init) }

    /// Names in the directory besides `known`.
    func leftovers(_ known: String...) throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: directory.path).filter { !(known + ["state"]).contains($0) }
    }

    func session(_ change: (inout HttpSessionConfig) -> Void = { _ in }) throws -> UInt64 {
        var config = SessionConfigBuilder.defaultSessionConfig()
        config.proxy = .direct
        change(&config)
        return try client.createSession(config)
    }

    func states(_ id: String) -> [HttpTransferState] { events.withLock { $0.filter { $0.transferId == id }.map(\.state) } }

    @discardableResult
    func end(_ id: String, timeout: TimeInterval = 20, file: StaticString = #filePath, line: UInt = #line) async throws -> TransferStateEvent {
        try await eventually(timeout: timeout, file: file, line: line) {
            self.events.withLock { $0.last { $0.transferId == id && ($0.state.isFinished || $0.state == .paused) } }
        }
    }

    func moved(_ id: String, _ bytes: UInt64) async throws {
        _ = try await eventually { self.progress.withLock { $0.first { $0.transferId == id && $0.bytesTransferred >= bytes } } }
    }
}

func eventually<Value: Sendable>(
    timeout: TimeInterval = 20,
    file: StaticString = #filePath,
    line: UInt = #line,
    for probe: () throws -> Value?
) async throws -> Value {
    let end = Date() + timeout
    while Date() < end {
        if let value = try probe() { return value }
        try await Task.sleep(nanoseconds: 5_000_000)
    }
    return try XCTUnwrap(try probe(), "timed out", file: file, line: line)
}

final class TransferTests: XCTestCase {
    private var bench: TransferBench!
    private var server: TestLoopbackServer { bench.server }
    private var client: HttpClient { bench.client }

    override func setUpWithError() throws { bench = try TransferBench() }
    override func tearDown() { bench.close() }

    private func download(
        _ path: String, to name: String = "file", id: String? = nil, headers: [HttpHeader] = [],
        policy: HttpConflictPolicy = .overwrite, sha256: [UInt8]? = nil, constraints: HttpNetworkConstraints? = nil,
        timeoutMs: UInt32 = 0
    ) -> DownloadRequest {
        DownloadRequest(
            transferId: id, url: server.baseURL + path, headers: headers, destPath: bench.file(name),
            conflictPolicy: policy, expectedSha256: sha256, mode: .foreground, constraints: constraints, timeoutMs: timeoutMs
        )
    }

    func testTransfersCarryTheSettingsOfTheirSession() async throws {
        let session = try bench.session {
            $0.defaultHeaders = [HttpHeader(name: "X-Session", value: "yes"), HttpHeader(name: "X-Both", value: "session")]
            $0.userAgent = "transfer-agent"
            $0.tracePropagation = .w3cTraceContext
        }
        let own = [HttpHeader(name: "X-Both", value: "own"), HttpHeader(name: "Range", value: "bytes=5-")]
        let down = try client.startDownload(sessionId: session, req: download("/download", headers: own))
        let up = try client.startUpload(sessionId: session, req: UploadRequest(
            url: server.baseURL + "/echo", method: .post, headers: own, body: .bytes(Array("body".utf8)), mode: .foreground
        ))
        for (id, path) in [(down, "/download"), (up, "/echo")] {
            let event = try await bench.end(id)
            XCTAssertEqual(event.state, .completed, path)
            XCTAssertNotNil(event.metrics, path)
            let headers = try XCTUnwrap(server.requests(to: path).first).headers
            XCTAssertEqual(headers["x-session"], "yes", path)
            XCTAssertEqual(headers["x-both"], "own", path)
            XCTAssertEqual(headers["user-agent"], "transfer-agent", path)
            XCTAssertEqual(headers["traceparent"]?.count, 55, path)
        }
        XCTAssertEqual(bench.content("file"), server.downloadableData, "the engine decides where a download begins")
        XCTAssertEqual(try bench.leftovers("file"), [])
        XCTAssertEqual(bench.states(down), [.queued, .running, .completed])
    }

    func testConstraintsBelongToTheTransfer() throws {
        let strict = HttpNetworkConstraints(allowsCellular: false, allowsExpensive: false, allowsConstrained: false)
        let relaxed = HttpNetworkConstraints(allowsCellular: true, allowsExpensive: true, allowsConstrained: true)
        for (session, own, expected) in [(relaxed, strict, false), (strict, relaxed, true), (strict, nil, false)]
            as [(HttpNetworkConstraints, HttpNetworkConstraints?, Bool)] {
            var config = SessionConfigBuilder.defaultSessionConfig()
            config.constraints = session
            let plan = try TransferPlan(
                id: nil, mode: .foreground, constraints: own, timeoutMs: 0, headers: [], isUpload: false, config: config
            )
            let request = try plan.request(url: "https://a.test/", method: .get, config: config)
            XCTAssertEqual(request.allowsCellularAccess, expected)
            XCTAssertEqual(request.allowsExpensiveNetworkAccess, expected)
            XCTAssertEqual(request.allowsConstrainedNetworkAccess, expected)
            let (carrier, _, _) = try SessionConfigBuilder.buildForegroundConfiguration(from: config)
            XCTAssertTrue(carrier.allowsCellularAccess, "the system would combine both")
        }
        let managed = try bench.engine.lookupSession(0)
        XCTAssertTrue(managed.foreground(waitsForConnectivity: false) === managed.urlSession)
        let waiting = managed.foreground(waitsForConnectivity: true)
        XCTAssertTrue(waiting.configuration.waitsForConnectivity)
        XCTAssertTrue(managed.foreground(waitsForConnectivity: true) === waiting)
    }

    func testRedirects() async throws {
        let two = try bench.session { $0.redirectPolicy = .follow(maxHops: 2) }
        let none = try bench.session { $0.redirectPolicy = .manual }
        let cases: [(UInt64, String, HttpTransferState)] = [
            (two, "/hops/1", .completed), (two, "/hops/2", .failed), (none, "/hops/0", .failed),
        ]
        for (session, path, expected) in cases {
            let id = try client.startDownload(sessionId: session, req: download(path))
            let state = try await bench.end(id).state
            XCTAssertEqual(state, expected, path)
        }
        let before = server.requests(to: "/download").count
        let id = try client.startUpload(sessionId: two, req: UploadRequest(
            url: server.baseURL + "/hops/0", method: .post, body: .bytes([1]), mode: .foreground
        ))
        let end = try await bench.end(id)
        XCTAssertEqual(end.state, .failed)
        XCTAssertEqual(end.statusCode, 307)
        XCTAssertEqual(server.requests(to: "/download").count, before, "uploads follow no redirect")
    }

    func testAnIdBelongsToOneActiveTransfer() async throws {
        let first = try client.startDownload(sessionId: 0, req: download("/download-throttled", id: "one"))
        assertStatus(.invalidArg) { try client.startDownload(sessionId: 0, req: download("/download", to: "b", id: "one")) }
        try client.cancelTransfer(first)
        try client.cancelTransfer(first)
        XCTAssertEqual(try client.listTransfers(0).map(\.state), [.cancelled])
        _ = try client.startDownload(sessionId: 0, req: download("/download", to: "b", id: "one"))
        _ = try await eventually { self.bench.states("one").last == .completed ? true : nil }
        XCTAssertEqual(try client.listTransfers(0).count, 1)
        assertStatus(.notFound) { try client.cancelTransfer("unknown") }
    }

    func testPausingIsRepeatableAndATokenWorksOnce() async throws {
        let id = try client.startDownload(sessionId: 0, req: download("/download-throttled"))
        try await bench.moved(id, 16_384)
        let first = try await client.pauseTransfer(id)
        let second = try await client.pauseTransfer(id)
        let token = try XCTUnwrap(first)
        XCTAssertEqual(second, token)
        XCTAssertEqual(try client.listTransfers(0).first?.state, .paused)
        assertStatus(.invalidArg, "still paused") { try client.startDownload(sessionId: 0, req: download("/download", id: id)) }

        let request = ResumeTransferRequest(transferId: id, resumeToken: token, conflictPolicy: .overwrite, mode: .foreground)
        XCTAssertEqual(try client.resumeTransfer(sessionId: 0, req: request), id)
        assertStatus(.invalidArg, "in use") { try client.resumeTransfer(sessionId: 0, req: request) }
        _ = try await eventually { self.bench.states(id).last == .completed ? true : nil }
        XCTAssertEqual(bench.content("file"), server.downloadableData)
        XCTAssertEqual(server.rangeRequestCount, 1)
        XCTAssertEqual(try client.listTransfers(0).count, 1)
        let finished = try await client.pauseTransfer(id)
        XCTAssertNil(finished)
        assertStatus(.codec) {
            try client.resumeTransfer(sessionId: 0, req: ResumeTransferRequest(resumeToken: [1, 2], mode: .foreground))
        }
        assertStatus(.permissionDenied, "the URL has to suit the session") {
            try client.resumeTransfer(sessionId: bench.session { $0.schemePolicy = .httpsOnly }, req: request)
        }
    }

    /// `URLSession` repeats the first request with its old headers, so other headers need a new one.
    func testResumingWithOtherHeadersStartsOver() async throws {
        let id = try client.startDownload(
            sessionId: 0, req: download("/download-throttled", headers: [HttpHeader(name: "Authorization", value: "old")])
        )
        try await bench.moved(id, 16_384)
        let paused = try await client.pauseTransfer(id)
        let resumed = try client.resumeTransfer(sessionId: 0, req: ResumeTransferRequest(
            resumeToken: XCTUnwrap(paused), headers: [HttpHeader(name: "Authorization", value: "new")], mode: .foreground
        ))
        let state = try await bench.end(resumed).state
        XCTAssertEqual(state, .completed)
        XCTAssertEqual(bench.content("file"), server.downloadableData)
        XCTAssertEqual(server.requests(to: "/download-throttled").map { $0.headers["authorization"] }, ["old", "new"])
        XCTAssertEqual(server.rangeRequestCount, 0)
    }

    func testADownloadWhosePartialFileIsGoneStartsOver() async throws {
        func partials() throws -> Set<String> {
            Set(try FileManager.default.contentsOfDirectory(atPath: NSTemporaryDirectory()).filter { $0.hasPrefix("CFNetworkDownload") })
        }
        let id = try client.startDownload(sessionId: 0, req: download("/download-throttled"))
        try await bench.moved(id, 16_384)
        let token = try await client.pauseTransfer(id)
        let data = try XCTUnwrap(ResumeToken.decode(XCTUnwrap(token)).resumeData)
        let text = String(decoding: data, as: Unicode.ASCII.self)
        let name = try XCTUnwrap(text.firstMatch(of: /CFNetworkDownload_\w+\.tmp/)).output
        XCTAssertTrue(try partials().contains(String(name)))
        try FileManager.default.removeItem(atPath: NSTemporaryDirectory() + name)
        let resumed = try client.resumeTransfer(
            sessionId: 0, req: ResumeTransferRequest(resumeToken: XCTUnwrap(token), mode: .foreground)
        )
        let state = try await bench.end(resumed)
        XCTAssertEqual(state.state, .completed, state.errorMessage ?? "")
        XCTAssertEqual(bench.content("file"), server.downloadableData)
    }

    func testCancellingAPausedDownloadDeletesItsPartialFile() async throws {
        let id = try client.startDownload(sessionId: 0, req: download("/download-throttled"))
        try await bench.moved(id, 16_384)
        let token = try await client.pauseTransfer(id)
        let data = try XCTUnwrap(ResumeToken.decode(XCTUnwrap(token)).resumeData)
        let name = try XCTUnwrap(String(decoding: data, as: Unicode.ASCII.self).firstMatch(of: /CFNetworkDownload_\w+\.tmp/)).output
        let path = NSTemporaryDirectory() + name
        XCTAssertTrue(FileManager.default.fileExists(atPath: path))
        try client.cancelTransfer(id)
        _ = try await eventually { FileManager.default.fileExists(atPath: path) ? nil : true }
    }

    func testFailuresLeaveTheDestinationAlone() async throws {
        try Data("mine".utf8).write(to: URL(fileURLWithPath: bench.file("file")))
        let wrong = [UInt8](repeating: 7, count: 32)
        for request in [download("/missing"), download("/download", sha256: wrong), download("/download-throttled", timeoutMs: 100)] {
            let id = try client.startDownload(sessionId: 0, req: request)
            let end = try await bench.end(id)
            XCTAssertEqual(end.state, .failed, request.url)
            XCTAssertNotNil(end.errorMessage)
            XCTAssertEqual(bench.content("file"), Array("mine".utf8), request.url)
        }
        // It appears while the download runs.
        let id = try client.startDownload(sessionId: 0, req: download("/download-throttled", to: "late", policy: .failIfExists))
        try await bench.moved(id, 1)
        try Data("theirs".utf8).write(to: URL(fileURLWithPath: bench.file("late")))
        let end = try await bench.end(id)
        XCTAssertEqual(end.state, .failed)
        XCTAssertEqual(bench.content("late"), Array("theirs".utf8))
        XCTAssertEqual(try bench.leftovers("file", "late"), [])
    }

    func testClosingASessionEndsItsTransfersAndForgetsThem() async throws {
        let session = try bench.session()
        let running = try client.startDownload(sessionId: session, req: download("/download-throttled"))
        try client.closeSession(session)
        XCTAssertThrowsError(try client.cancelTransfer(running))
        let state = try await bench.end(running).state
        XCTAssertEqual(state, .cancelled)
        assertStatus(.notFound) { try client.startDownload(sessionId: session, req: download("/download")) }
        // Its id is free again.
        _ = try client.startDownload(sessionId: 0, req: download("/download", id: running))
    }

    /// The system ends background tasks when the user closes the app in the app switcher.
    func testTasksTheSystemGaveUpContinueUnlessTheyMightBeAppliedTwice() async throws {
        final class Idle: NSObject, URLSessionTaskDelegate {}
        let file = URL(fileURLWithPath: bench.file("body"))
        try Data("body".utf8).write(to: file)
        let evicted = NSError(domain: NSURLErrorDomain, code: NSURLErrorCancelled, userInfo: [
            NSURLErrorBackgroundTaskCancelledReasonKey: NSURLErrorCancelledReasonUserForceQuitApplication,
        ])
        let config = SessionConfigBuilder.defaultSessionConfig()
        let session = try bench.engine.lookupSession(0)
        for (method, expected) in [(HttpMethod.get, HttpTransferState.completed), (.put, .completed), (.post, .failed)] {
            let key = "\(method)"
            let plan = try TransferPlan(
                id: key, mode: .foreground, constraints: nil, timeoutMs: 0,
                headers: [HttpHeader(name: "Authorization", value: key)], isUpload: method != .get, config: config
            )
            let path = method == .get ? "/download" : "/echo"
            let request = try plan.request(url: server.baseURL + path, method: method, config: config)
            var record = plan.record(
                key: key, partial: key, request: request, dest: method == .get ? bench.file("file") : nil, method: method
            )
            if method != .get { record.source = StoredPath(file.path) }
            let transfer = Transfer(
                record, sessionId: 0, in: session.delegate.transfers, journal: nil, events: bench.engine.transferEvents
            )
            try transfer.accept()
            // Never started, as if its process had been gone.
            let task = method == .get ? session.urlSession.downloadTask(with: request)
                : session.urlSession.uploadTask(with: request, fromFile: file)
            transfer.ended(task, error: evicted, in: session.urlSession)
            let end = try await bench.end(key)
            XCTAssertEqual(end.state, expected, "\(key): \(end.errorMessage ?? "")")
            let sent = server.requests(to: path).filter { $0.method == key.uppercased() }
            XCTAssertEqual(sent.map { $0.headers["authorization"] }, expected == .completed ? [key] : [])
        }
        XCTAssertEqual(bench.content("file"), server.downloadableData)
    }

    func testAMoveThatWasInterruptedIsCompleted() throws {
        let dest = bench.file("dest")
        func recover(staged: String?, dest content: String?, exclusive: Bool, bytes: UInt64 = 4) throws -> Bool {
            let delivery = Delivery(dest: dest, key: "k", exclusive: exclusive)
            for (path, content) in [(dest + ".nvpart.k", staged), (dest, content)] {
                try? FileManager.default.removeItem(atPath: path)
                try content.map { try Data($0.utf8).write(to: URL(fileURLWithPath: path)) }
            }
            return try delivery.recover(bytes: bytes)
        }
        for exclusive in [false, true] {
            XCTAssertTrue(try recover(staged: "data", dest: nil, exclusive: exclusive), "before the move")
            XCTAssertEqual(bench.content("dest"), Array("data".utf8))
            XCTAssertTrue(try recover(staged: nil, dest: "data", exclusive: exclusive), "after the move")
            XCTAssertFalse(try recover(staged: nil, dest: nil, exclusive: exclusive), "the file is gone")
            XCTAssertFalse(try recover(staged: "da", dest: nil, exclusive: exclusive), "not all of it")
        }
        XCTAssertTrue(try recover(staged: "data", dest: "old", exclusive: false))
        XCTAssertEqual(bench.content("dest"), Array("data".utf8))
        XCTAssertThrowsError(try recover(staged: "data", dest: "mine", exclusive: true))
        XCTAssertEqual(bench.content("dest"), Array("mine".utf8))
        let linked = Delivery(dest: dest, key: "k", exclusive: true)
        try? FileManager.default.removeItem(atPath: dest + ".nvpart.k")
        XCTAssertEqual(link(dest, dest + ".nvpart.k"), 0)
        XCTAssertTrue(try linked.recover(bytes: 4), "linked under both names")
        XCTAssertEqual(try bench.leftovers("dest"), [])
    }
}
