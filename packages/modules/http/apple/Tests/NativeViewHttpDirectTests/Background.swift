import Foundation
import NativeViewHost
@testable import NativeViewHttpDirect
import XCTest

private let childVariable = "NV_HTTP_BACKGROUND_CHILD"

/// What the first run of an app does before it dies. Runs in a process of its own.
private struct FirstRun: Codable {
    var url: String
    var directory: String
    var identifier: String
    var id = "transfer"
    var dest: String?
    var upload: String?
    var sha256: Data?
    var exclusive = false
    var pauses = false
    /// Dies before the transfer begins rather than when it has moved something.
    var diesEarly = false
}

private func backgroundConfig(_ identifier: String, _ change: (inout HttpSessionConfig) -> Void = { _ in }) -> HttpSessionConfig {
    var config = SessionConfigBuilder.defaultSessionConfig()
    config.proxy = .direct
    config.cookies.mode = .disabled
    config.backgroundSessionId = identifier
    config.defaultHeaders = [HttpHeader(name: "Authorization", value: "Bearer top-secret")]
    change(&config)
    return config
}

final class BackgroundTests: XCTestCase {
    private var bench: TransferBench!
    private var identifier = ""
    private var server: TestLoopbackServer { bench.server }
    private var client: HttpClient { bench.client }

    override func setUpWithError() throws {
        bench = try TransferBench()
        identifier = "com.nativeview.http.test.\(UUID().uuidString)"
    }

    override func tearDown() {
        // Leaves nothing with the system, whatever the test ended with.
        if let id = try? client.createSession(backgroundConfig(identifier)) { try? client.closeSession(id) }
        bench.close()
    }

    private func download(_ path: String, to name: String = "file", id: String? = "transfer", options: BackgroundTransferOptions = .init())
        -> DownloadRequest {
        DownloadRequest(transferId: id, url: server.baseURL + path, destPath: bench.file(name), mode: .background(options))
    }

    private func records() throws -> [URL] {
        let root = bench.directory.appendingPathComponent("state")
        return FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)?.compactMap { $0 as? URL }
            .filter { ["transfer", "body", "tmp"].contains($0.pathExtension) } ?? []
    }

    /// Runs `run` in a process that is killed without warning.
    private func dies(_ run: FirstRun) async throws {
        let child = Process()
        child.executableURL = URL(fileURLWithPath: ProcessInfo.processInfo.arguments[0])
        child.arguments = ["-XCTest", "NativeViewHttpDirectTests.BackgroundChild", Bundle(for: Self.self).bundlePath]
        child.environment = ProcessInfo.processInfo.environment.merging(
            [childVariable: String(decoding: try JSONEncoder().encode(run), as: UTF8.self)]
        ) { $1 }
        (child.standardOutput, child.standardError) = (FileHandle.nullDevice, FileHandle.nullDevice)
        try child.run()
        _ = try await eventually(timeout: 60) { child.isRunning ? nil : true }
        XCTAssertEqual(child.terminationReason, .uncaughtSignal, "the first run did not get as far as it should")
        XCTAssertEqual(child.terminationStatus, SIGKILL)
        XCTAssertTrue(FileManager.default.fileExists(atPath: run.directory + "/state/done"), "killed by somebody else")
    }

    private func firstRun(_ path: String, dest: String? = "file", upload: String? = nil) -> FirstRun {
        FirstRun(
            url: server.baseURL + path, directory: bench.directory.path, identifier: identifier,
            dest: dest.map(bench.file), upload: upload
        )
    }

    // MARK: - The process ended

    func testADownloadOutlivesItsProcess() async throws {
        var run = firstRun("/download-throttled")
        run.sha256 = Data(server.downloadableSha256)
        try await dies(run)
        for record in try records() {
            let content = String(decoding: try Data(contentsOf: record), as: UTF8.self)
            XCTAssertFalse(content.contains("top-secret"), "the system keeps the request, so the record need not")
        }
        let session = try client.createSession(backgroundConfig(identifier))
        let listed = try client.listTransfers(session)
        XCTAssertEqual(listed.map(\.transferId), ["transfer"])
        XCTAssertEqual(listed.first?.destPath, bench.file("file"))
        XCTAssertEqual(listed.first?.sessionId, session)
        let end = try await bench.end("transfer")
        XCTAssertEqual(end.state, .completed, end.errorMessage ?? "")
        XCTAssertEqual(end.statusCode, 200)
        XCTAssertEqual(bench.content("file"), server.downloadableData)
        XCTAssertEqual(server.requests(to: "/download-throttled").count, 1, "the system went on, nothing began again")
        XCTAssertEqual(try bench.leftovers("file"), [])

        XCTAssertEqual(try client.listTransfers(session).map(\.state), [.completed])
        XCTAssertEqual(try records().count, 1)
        try client.ackBackgroundSession(identifier)
        XCTAssertEqual(try client.listTransfers(session), [])
        XCTAssertEqual(try records(), [])
    }

    func testWhatEndedWhileTheAppWasGoneIsReported() async throws {
        var run = firstRun("/download")
        run.diesEarly = true
        try await dies(run)
        _ = try await eventually { self.server.requests(to: "/download").first }
        try await Task.sleep(nanoseconds: 500_000_000)
        XCTAssertNil(bench.content("file"))
        let session = try client.createSession(backgroundConfig(identifier))
        let end = try await bench.end("transfer")
        XCTAssertEqual(end.state, .completed, end.errorMessage ?? "")
        XCTAssertEqual(bench.content("file"), server.downloadableData)
        // The result survives another run.
        try client.closeSession(session)
        let again = try client.createSession(backgroundConfig(identifier))
        XCTAssertEqual(try client.listTransfers(again).map(\.state), [.completed])
    }

    func testAFailureWhileTheAppWasGoneIsReported() async throws {
        var run = firstRun("/missing")
        run.diesEarly = true
        try await dies(run)
        _ = try await eventually { self.server.requests(to: "/missing").first }
        _ = try client.createSession(backgroundConfig(identifier))
        let end = try await bench.end("transfer")
        XCTAssertEqual(end.state, .failed)
        XCTAssertEqual(end.statusCode, 404, end.errorMessage ?? "")
        XCTAssertNil(bench.content("file"))
    }

    func testAnUploadOutlivesItsProcessAndIsSentOnce() async throws {
        var run = firstRun("/echo", dest: nil, upload: "a body from memory")
        run.diesEarly = true
        try await dies(run)
        XCTAssertEqual(server.requests(to: "/echo").count, 0)
        let session = try client.createSession(backgroundConfig(identifier))
        let end = try await bench.end("transfer")
        XCTAssertEqual(end.state, .completed, end.errorMessage ?? "")
        let requests = server.requests(to: "/echo")
        XCTAssertEqual(requests.map(\.method), ["POST"])
        XCTAssertEqual(requests.first?.bodyLength, 18)
        XCTAssertEqual(requests.first?.headers["authorization"], "Bearer top-secret")
        XCTAssertEqual(try client.listTransfers(session).first?.isUpload, true)
        XCTAssertEqual(try records().map(\.pathExtension), ["transfer"], "the staged body is gone")
    }

    func testAPausedDownloadCanBeResumedByTheNextRun() async throws {
        var run = firstRun("/download-throttled")
        run.pauses = true
        try await dies(run)
        let session = try client.createSession(backgroundConfig(identifier))
        XCTAssertEqual(try client.listTransfers(session).map(\.state), [.paused])
        let token = try await client.pauseTransfer("transfer")
        _ = try client.resumeTransfer(sessionId: session, req: ResumeTransferRequest(
            transferId: "transfer", resumeToken: XCTUnwrap(token), mode: .background(BackgroundTransferOptions())
        ))
        _ = try await eventually { self.bench.states("transfer").last?.isFinished == true ? true : nil }
        XCTAssertEqual(try client.listTransfers(session).map(\.state), [.completed])
        XCTAssertEqual(bench.content("file"), server.downloadableData)
    }

    func testDamagedAndMissingRecords() async throws {
        try await dies(firstRun("/download-throttled"))
        let record = try XCTUnwrap(records().first)
        try Data("garbage".utf8).write(to: record)
        try Data("x".utf8).write(to: record.deletingPathExtension().appendingPathExtension("body"))
        let session = try client.createSession(backgroundConfig(identifier))
        XCTAssertEqual(try client.listTransfers(session), [])
        XCTAssertEqual(try records(), [], "nothing can use them any more")
        // The system's task would otherwise wake the app for nothing.
        let link = try XCTUnwrap(bench.engine.findBackground(identifier)?.background)
        _ = try await waitForNoTasks(link)
        XCTAssertNil(bench.content("file"))
    }

    private func waitForNoTasks(_ link: BackgroundTransfers) async throws {
        let left = NvLockedState(-1)
        for _ in 0..<200 where left.value != 0 {
            try link.start(discretionary: false) { $0.getAllTasks { tasks in left.value = tasks.count } }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        XCTAssertEqual(left.value, 0)
    }

    func testATransferTheSystemHasForgottenFails() async throws {
        let first = try TransferJournal(root: bench.directory.appendingPathComponent("state"), identifier: identifier)
        func record(_ key: String, received: Bool = false) throws {
            var record = TransferRecord(
                key: key, partial: key, transferId: key, url: "https://a.test/", dest: StoredPath(bench.file(key)), isRepeatable: true
            )
            (record.received, record.bytes, record.state) = (received, 4, .running)
            try first.write(record)
        }
        try record("lost")
        // The run ended between storing the file and moving it to its destination.
        try record("stored", received: true)
        try Data("data".utf8).write(to: URL(fileURLWithPath: bench.file("stored") + ".nvpart.stored"))
        assertStatus(.invalidArg, "another process has it open") { try client.createSession(backgroundConfig(identifier)) }
        first.close()
        let session = try client.createSession(backgroundConfig(identifier))
        XCTAssertEqual(try client.listTransfers(session).first { $0.transferId == "stored" }?.state, .completed)
        XCTAssertEqual(bench.content("stored"), Array("data".utf8))
        let state = try await bench.end("lost").state
        XCTAssertEqual(state, .failed)
    }

    // MARK: - The engine ended

    func testTransfersGoOnWithoutTheirEngineAndTheNextOneFindsThem() async throws {
        let earlier = try TransferBench(server: server, directory: bench.directory)
        let old = try earlier.client.createSession(backgroundConfig(identifier))
        _ = try earlier.client.startDownload(sessionId: old, req: download("/download-held"))
        _ = try earlier.client.startDownload(sessionId: old, req: download("/download", to: "second", id: "second"))
        try await earlier.moved("transfer", 1)
        assertStatus(.invalidArg, "one session per identifier") { try client.createSession(backgroundConfig(identifier)) }
        earlier.engine.shutdown()
        assertStatus(.unsupported, "running transfers keep their TLS versions") {
            try client.createSession(backgroundConfig(identifier) { $0.tls.minVersion = .tls13 })
        }
        let session = try client.createSession(backgroundConfig(identifier))
        XCTAssertEqual(try client.listTransfers(session).map(\.transferId).sorted(), ["second", "transfer"])
        server.release()
        _ = try await eventually { try self.client.listTransfers(session).allSatisfy { $0.state == .completed } ? true : nil }
        XCTAssertEqual(bench.content("file"), server.downloadableData)
        XCTAssertEqual(bench.content("second"), server.downloadableData)
    }

    func testClosingCancelsAndTheIdentifierIsFreeAtOnce() async throws {
        let session = try client.createSession(backgroundConfig(identifier))
        _ = try client.startDownload(sessionId: session, req: download("/download-held"))
        try await bench.moved("transfer", 1)
        try client.closeSession(session)
        let state = try await bench.end("transfer").state
        XCTAssertEqual(state, .cancelled)
        let next = try client.createSession(backgroundConfig(identifier) { $0.tls.minVersion = .tls13 })
        XCTAssertEqual(try client.listTransfers(next), [])
        XCTAssertEqual(try records(), [])
        XCTAssertEqual(try bench.leftovers(), [])
    }

    // MARK: - What the system decides

    /// It follows redirects without asking, so the outcome is judged afterwards.
    func testRedirectsTheSystemFollowed() async throws {
        let session = try client.createSession(backgroundConfig(identifier) { $0.redirectPolicy = .follow(maxHops: 2) })
        for (path, state) in [("/hops/1", HttpTransferState.completed), ("/hops/2", .failed)] {
            let id = try client.startDownload(sessionId: session, req: download(path, to: "redirected", id: path))
            let end = try await bench.end(id)
            XCTAssertEqual(end.state, state, "\(path): \(end.errorMessage ?? "")")
        }
        let upload = try client.startUpload(sessionId: session, req: UploadRequest(
            url: server.baseURL + "/hops/0", method: .put, body: .bytes([1]), mode: .background(BackgroundTransferOptions())
        ))
        let end = try await bench.end(upload)
        XCTAssertEqual(end.state, .failed)
        XCTAssertEqual(try bench.leftovers("redirected"), [])
    }

    func testTransfersTheSystemMayDelayHaveTheirOwnSession() async throws {
        let session = try client.createSession(backgroundConfig(identifier))
        let options = BackgroundTransferOptions(discretionary: true)
        _ = try client.startDownload(sessionId: session, req: download("/download", options: options))
        let link = try XCTUnwrap(bench.engine.findBackground(identifier)?.background)
        XCTAssertTrue(try link.start(discretionary: true) { $0.configuration.isDiscretionary })
        XCTAssertFalse(try link.start(discretionary: false) { $0.configuration.isDiscretionary })
        XCTAssertTrue(link.transfers.all.allSatisfy(\.record.discretionary))
    }

    func testATransferWaitsForItsTime() async throws {
        let session = try client.createSession(backgroundConfig(identifier))
        let later = Int64((Date().timeIntervalSince1970 + 3600) * 1000)
        var request = download("/download", options: BackgroundTransferOptions(earliestBeginUnixMs: later))
        request.timeoutMs = 50
        _ = try client.startDownload(sessionId: session, req: request)
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(try client.listTransfers(session).map(\.state), [.queued], "the time limit counts from the beginning")
        try client.cancelTransfer("transfer")
        XCTAssertEqual(try records(), [])
    }

    // MARK: - Events of the system

    func testHandlersOfTheSystemAreCalledOnceTheAppIsDone() async throws {
        let calls = NvLockedState<[String]>([])
        func woken(_ name: String, _ label: String) {
            bench.engine.handleEventsForBackgroundURLSession(identifier: name) {
                XCTAssertTrue(Thread.isMainThread)
                calls.withLock { $0.append(label) }
            }
        }
        assertStatus(.notFound) { try client.ackBackgroundSession(identifier) }
        // The system wakes the app before the app has created its session.
        woken(identifier, "first")
        woken(identifier, "replaced it")
        _ = try await eventually { calls.value == ["first"] ? true : nil }
        _ = try client.createSession(backgroundConfig(identifier))
        woken(identifier + ".discretionary", "delayed")
        woken("somebody.else", "other")
        try client.ackBackgroundSession(identifier)
        _ = try await eventually { calls.value.count == 3 ? true : nil }
        XCTAssertEqual(calls.value, ["first", "replaced it", "delayed"])
        try client.ackBackgroundSession(identifier)
    }

    func testRecordsStayOutOfBackupsAndFollowTheContainer() throws {
        let journal = try TransferJournal(root: bench.directory, identifier: "backup")
        XCTAssertEqual(try journal.directory.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
        let mode = try FileManager.default.attributesOfItem(atPath: journal.directory.path)[.posixPermissions] as? Int
        XCTAssertEqual(mode, 0o700)
        let encoded = try JSONEncoder().encode([StoredPath(NSHomeDirectory() + "/Documents/a"), StoredPath("/tmp/b")])
        XCTAssertEqual(try JSONDecoder().decode([String].self, from: encoded), ["~/Documents/a", "/tmp/b"])
        XCTAssertEqual(try JSONDecoder().decode([StoredPath].self, from: encoded).first?.path, NSHomeDirectory() + "/Documents/a")
    }
}

/// The first run of `BackgroundTests.dies`.
final class BackgroundChild: XCTestCase {
    func testFirstRun() async throws {
        guard let text = ProcessInfo.processInfo.environment[childVariable] else {
            throw XCTSkip("only runs as a child of BackgroundTests")
        }
        let run = try JSONDecoder().decode(FirstRun.self, from: Data(text.utf8))
        let engine = AppleUrlSessionEngine(stateDirectory: URL(fileURLWithPath: run.directory).appendingPathComponent("state"))
        let client = HttpClient(transport: engine)
        let session = try client.createSession(backgroundConfig(run.identifier))
        let begin = run.diesEarly ? Int64((Date().timeIntervalSince1970 + 1) * 1000) : nil
        let mode = HttpTransferMode.background(BackgroundTransferOptions(earliestBeginUnixMs: begin))
        if let body = run.upload {
            _ = try client.startUpload(sessionId: session, req: UploadRequest(
                transferId: run.id, url: run.url, method: .post, body: .bytes(Array(body.utf8)), mode: mode
            ))
        } else {
            _ = try client.startDownload(sessionId: session, req: DownloadRequest(
                transferId: run.id, url: run.url, destPath: XCTUnwrap(run.dest),
                conflictPolicy: run.exclusive ? .failIfExists : .overwrite, expectedSha256: run.sha256.map(Array.init), mode: mode
            ))
        }
        if !run.diesEarly {
            _ = try await eventually { try client.listTransfers(session).first { $0.bytesTransferred > 0 } }
        }
        if run.pauses { _ = try await client.pauseTransfer(run.id) }
        try Data().write(to: URL(fileURLWithPath: run.directory + "/state/done"))
        kill(getpid(), SIGKILL)
    }
}
