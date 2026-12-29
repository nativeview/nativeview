import CryptoKit
import Foundation
import NativeViewHost
import NativeViewHttpDirect
import XCTest

extension AppleUrlSessionEngineTests {
    func testDownloadSha256ConflictPolicyAndPauseResume() async throws {
        let server = try TestLoopbackServer(downloadSize: 256 * 1024)
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeTestSessionConfig())

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-dl-tests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let stateEvents = NvLockedState<[TransferStateEvent]>([])
        let progressEvents = NvLockedState<[TransferProgress]>([])
        let sTask = Task {
            for try await ev in client.transferState { stateEvents.withLock { $0.append(ev.event) } }
        }
        let pTask = Task {
            for try await ev in client.transferProgress { progressEvents.withLock { $0.append(ev.progress) } }
        }
        defer { sTask.cancel(); pTask.cancel() }
        try await Task.sleep(nanoseconds: 30_000_000)

        // 1. Download with matching expectedSha256
        let okDest = tempDir.appendingPathComponent("ok.bin")
        let dl1 = try client.startDownload(
            sessionId: sid,
            req: DownloadRequest(
                url: "\(server.baseURL)/download",
                destPath: okDest.path,
                conflictPolicy: .overwrite,
                expectedSha256: server.downloadableSha256,
                mode: .foreground
            )
        )
        for _ in 0..<200 {
            if stateEvents.withLock({ $0.contains(where: { $0.transferId == dl1 && $0.state == .completed }) }) { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertTrue(stateEvents.withLock { $0.contains(where: { $0.transferId == dl1 && $0.state == .completed }) })
        XCTAssertEqual(Array(try Data(contentsOf: okDest)), server.downloadableData)

        // 2. ConflictPolicy.failIfExists rejects immediately when dest already exists
        XCTAssertThrowsError(try client.startDownload(
            sessionId: sid,
            req: DownloadRequest(
                url: "\(server.baseURL)/download",
                destPath: okDest.path,
                conflictPolicy: .failIfExists,
                mode: .foreground
            )
        )) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        // 3. Mismatched SHA-256 fails and does NOT create destPath
        let badDest = tempDir.appendingPathComponent("bad-sha.bin")
        let wrongSha = [UInt8](repeating: 0xAA, count: 32)
        let dlBad = try client.startDownload(
            sessionId: sid,
            req: DownloadRequest(
                url: "\(server.baseURL)/download",
                destPath: badDest.path,
                conflictPolicy: .overwrite,
                expectedSha256: wrongSha,
                mode: .foreground
            )
        )
        for _ in 0..<200 {
            if stateEvents.withLock({ $0.contains(where: { $0.transferId == dlBad && $0.state == .failed }) }) { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertTrue(stateEvents.withLock { $0.contains(where: { $0.transferId == dlBad && $0.state == .failed }) })
        XCTAssertFalse(FileManager.default.fileExists(atPath: badDest.path))

        // 4. Pause + Resume completing identically via Range/206
        let resumeDest = tempDir.appendingPathComponent("resumed.bin")
        let dlPause = try client.startDownload(
            sessionId: sid,
            req: DownloadRequest(
                url: "\(server.baseURL)/download-throttled",
                destPath: resumeDest.path,
                conflictPolicy: .overwrite,
                expectedSha256: server.downloadableSha256,
                mode: .foreground
            )
        )
        // Wait until some bytes have arrived so URLSession has partial data to produce resumeData
        for _ in 0..<200 {
            let received = progressEvents.withLock {
                $0.filter { $0.transferId == dlPause }.map(\.bytesTransferred).max() ?? 0
            }
            if received >= 16_384 { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let resumeToken = try await client.pauseTransfer(dlPause)
        let tokenBytes = try XCTUnwrap(resumeToken, "a paused download has a token")
        XCTAssertFalse(tokenBytes.isEmpty)
        let dlResumed = try client.resumeTransfer(
            sessionId: sid,
            req: ResumeTransferRequest(
                resumeToken: tokenBytes,
                destPath: nil, // exercises remembered destPath fallback
                conflictPolicy: .overwrite,
                expectedSha256: server.downloadableSha256,
                mode: .foreground
            )
        )
        for _ in 0..<400 {
            if stateEvents.withLock({ $0.contains(where: { $0.transferId == dlResumed && $0.state == .completed }) }) { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertTrue(stateEvents.withLock { $0.contains(where: { $0.transferId == dlResumed && $0.state == .completed }) })
        XCTAssertGreaterThanOrEqual(server.rangeRequestCount, 1, "Expected HTTP Range 206 resume request")
        XCTAssertEqual(Array(try Data(contentsOf: resumeDest)), server.downloadableData)
    }

    func testBackgroundSessionAckListTransfersAndCancel() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let bgId = "com.nativeview.http.test.bg.\(UUID().uuidString)"
        let sid = try client.createSession(makeTestSessionConfig(backgroundSessionId: bgId))

        // Background completion handler invoked exactly once by ackBackgroundSession
        let ackCount = NvLockedState(0)
        engine.handleEventsForBackgroundURLSession(identifier: bgId) {
            ackCount.withLock { $0 += 1 }
        }
        try client.ackBackgroundSession(bgId)
        try await Task.sleep(nanoseconds: 30_000_000)
        XCTAssertEqual(ackCount.withLock { $0 }, 1)
        // Second ack is a safe no-op
        try client.ackBackgroundSession(bgId)
        try await Task.sleep(nanoseconds: 20_000_000)
        XCTAssertEqual(ackCount.withLock { $0 }, 1)

        // listTransfers & cancelTransfer
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-bg-tests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let cancelDest = tempDir.appendingPathComponent("cancel.bin")
        let tid = try client.startDownload(
            sessionId: sid,
            req: DownloadRequest(
                transferId: "stable-dl-1",
                url: "\(server.baseURL)/download-throttled",
                destPath: cancelDest.path,
                conflictPolicy: .overwrite,
                mode: .foreground
            )
        )
        XCTAssertEqual(tid, "stable-dl-1")
        let listBefore = try client.listTransfers(sid)
        XCTAssertTrue(listBefore.contains(where: { $0.transferId == "stable-dl-1" && !$0.isUpload }))

        try client.cancelTransfer(tid)
        let listAfter = try client.listTransfers(sid)
        let entry = try XCTUnwrap(listAfter.first(where: { $0.transferId == "stable-dl-1" }))
        XCTAssertEqual(entry.state, .cancelled)
    }
}
