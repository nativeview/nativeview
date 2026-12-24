import CryptoKit
import Foundation
import NativeViewHost
import NativeViewHttpDirect
import Security
import XCTest

final class AppleUrlSessionEngineTests: XCTestCase {
    private func makeTestSessionConfig(
        schemePolicy: HttpSchemePolicy = .httpAndHttps,
        cache: HttpCacheConfig = HttpCacheConfig(
            policy: .useProtocol,
            memoryCapacityBytes: 4 * 1024 * 1024,
            diskCapacityBytes: 0,
            diskPath: nil
        ),
        cookies: HttpCookieConfig = HttpCookieConfig(mode: .ephemeral, storagePath: nil),
        redirectPolicy: HttpRedirectPolicy = .follow(maxHops: 5),
        tracePropagation: HttpTracePropagation = .disabled,
        backgroundSessionId: String? = nil
    ) -> HttpSessionConfig {
        HttpSessionConfig(
            engine: .platform,
            ssrfPolicy: .allowAll,
            schemePolicy: schemePolicy,
            tls: HttpTlsConfig(minVersion: .tls12, maxVersion: .tls13),
            proxy: .direct,
            cache: cache,
            cookies: cookies,
            constraints: HttpNetworkConstraints(
                allowsCellular: true,
                allowsExpensive: true,
                allowsConstrained: true,
                waitsForConnectivity: false
            ),
            redirectPolicy: redirectPolicy,
            defaultHeaders: [],
            userAgent: "NativeViewHttpAppleTest/2.0",
            tracePropagation: tracePropagation,
            backgroundSessionId: backgroundSessionId
        )
    }

    func testCapabilitiesAndSessionLifecycle() throws {
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.http2)
        XCTAssertTrue(caps.http3)
        XCTAssertTrue(caps.streamingResponse)
        XCTAssertTrue(caps.streamingRequest)
        XCTAssertTrue(caps.multipartFileStream)
        XCTAssertTrue(caps.backgroundDownload)
        XCTAssertTrue(caps.backgroundUpload)
        XCTAssertTrue(caps.pauseResume)
        XCTAssertTrue(caps.certPinning)
        XCTAssertTrue(caps.mtlsOsKeystore)
        XCTAssertTrue(caps.systemProxy)
        XCTAssertTrue(caps.authChallenges)
        XCTAssertTrue(caps.httpCache)
        XCTAssertTrue(caps.cookieJar)
        XCTAssertTrue(caps.webviewCookieSync)
        XCTAssertTrue(caps.transactionMetrics)
        XCTAssertTrue(caps.keepaliveBeacon)
        XCTAssertFalse(caps.hardenedSsrf)

        // Create and close an isolated session
        let sid = try client.createSession(makeTestSessionConfig())
        XCTAssertGreaterThan(sid, 0)
        try client.closeSession(sid)

        // Closing default session 0 is rejected
        XCTAssertThrowsError(try client.closeSession(0)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        // Closing already closed session returns notFound
        XCTAssertThrowsError(try client.closeSession(sid)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
        }

        // The platform engine refuses every address policy it cannot enforce.
        for policy in [HttpSsrfPolicy.blockNonGlobal, .blockPrivate, .allowLoopback] {
            var badSsrf = makeTestSessionConfig()
            badSsrf.ssrfPolicy = policy
            XCTAssertThrowsError(try client.createSession(badSsrf)) { err in
                XCTAssertEqual(err as? DirectError, .status(ModStatus.unsupported.rawValue))
            }
        }

        // Inverted TLS version bounds rejected
        var badTls = makeTestSessionConfig()
        badTls.tls.minVersion = .tls13
        badTls.tls.maxVersion = .tls12
        XCTAssertThrowsError(try client.createSession(badTls)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
    }

    func testBufferedSendTransactionMetricsKeepAliveAndRedirects() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let sid = try client.createSession(makeTestSessionConfig(tracePropagation: .w3cTraceContext))

        // First request establishes keep-alive connection and injects W3C traceparent
        let r1 = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .get,
                url: "\(server.baseURL)/keepalive",
                timeoutMs: 5_000,
                followRedirects: true
            )
        )
        XCTAssertEqual(r1.status, 200)
        let body1 = String(decoding: r1.body, as: UTF8.self)
        XCTAssertTrue(body1.hasPrefix("ok-GET-00-"), "Expected W3C traceparent, got \(body1)")
        let m1 = try XCTUnwrap(r1.metrics)
        XCTAssertEqual(m1.`protocol`, .http11)
        XCTAssertFalse(m1.fromCache)
        XCTAssertGreaterThan(m1.requestWireBytes, 0)
        XCTAssertGreaterThan(m1.responseWireBytes, 0)
        XCTAssertEqual(m1.responseDecodedBytes, UInt64(r1.body.count))
        XCTAssertEqual(m1.remoteIp, "127.0.0.1")

        // Second request on same session reuses keep-alive connection
        let r2 = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .get,
                url: "\(server.baseURL)/keepalive",
                timeoutMs: 5_000,
                followRedirects: true
            )
        )
        XCTAssertEqual(r2.status, 200)
        let m2 = try XCTUnwrap(r2.metrics)
        XCTAssertTrue(m2.reusedConnection, "Expected URLSession keep-alive connection reuse")

        // Cross-origin redirect strips Authorization header
        let redirResp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .get,
                url: "\(server.baseURL)/redirect-cross-origin",
                headers: [HttpHeader(name: "Authorization", value: "Bearer top-secret")],
                timeoutMs: 5_000,
                followRedirects: true
            )
        )
        XCTAssertEqual(redirResp.status, 200)
        XCTAssertEqual(String(decoding: redirResp.body, as: UTF8.self), "auth:STRIPPED")
        XCTAssertNil(server.lastRedirectAuthHeader)

        // Manual redirect policy returns 302 directly
        let manualResp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .get,
                url: "\(server.baseURL)/redirect-cross-origin",
                timeoutMs: 5_000,
                followRedirects: false
            )
        )
        XCTAssertEqual(manualResp.status, 302)

        // Redirect loop exceeds max hops and fails cleanly
        do {
            _ = try await client.sendWithSession(
                sessionId: sid,
                req: HttpRequest(
                    method: .get,
                    url: "\(server.baseURL)/redirect-loop",
                    timeoutMs: 5_000,
                    followRedirects: true,
                    redirectPolicyOverride: .follow(maxHops: 2)
                )
            )
            XCTFail("Expected redirect loop to fail")
        } catch let err as DirectError {
            XCTAssertEqual(err, .status(ModStatus.ioError.rawValue))
        }
    }

    func testCreditGatedStreamingBackpressureAndCancellation() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeTestSessionConfig())

        let headCollector = NvLockedState<[HttpResponseHeadEvent]>([])
        let chunkCollector = NvLockedState<[HttpStreamChunkEvent]>([])
        let closedCollector = NvLockedState<[HttpStreamClosedEvent]>([])

        let headTask = Task {
            for try await ev in client.responseHead { headCollector.withLock { $0.append(ev) } }
        }
        let chunkTask = Task {
            for try await ev in client.streamChunk { chunkCollector.withLock { $0.append(ev) } }
        }
        let closedTask = Task {
            for try await ev in client.streamClosed { closedCollector.withLock { $0.append(ev) } }
        }
        defer {
            headTask.cancel()
            chunkTask.cancel()
            closedTask.cancel()
        }
        try await Task.sleep(nanoseconds: 30_000_000)

        // Open stream with initialReadCredits = 0 -> responseHead arrives, ZERO chunk bytes delivered!
        let streamId = try client.openStream(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/stream", timeoutMs: 10_000),
            initialReadCredits: 0
        )

        // Wait for responseHead
        for _ in 0..<100 {
            if headCollector.withLock({ $0.contains(where: { $0.streamId == streamId }) }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let head = try XCTUnwrap(headCollector.withLock { $0.first(where: { $0.streamId == streamId }) })
        XCTAssertEqual(head.head.status, 200)

        // Wait 120ms with 0 credits and verify strict backpressure: zero bytes delivered!
        try await Task.sleep(nanoseconds: 120_000_000)
        let bytesWithZeroCredits = chunkCollector.withLock {
            $0.filter { $0.streamId == streamId }.reduce(0) { $0 + $1.chunk.count }
        }
        XCTAssertEqual(bytesWithZeroCredits, 0, "Zero credits must stall chunk delivery")

        // Grant incremental credits (4 KiB, 12 KiB, then remaining) and verify exact byte order
        try client.grantReadCredits(streamId: streamId, additionalBytes: 4096)
        try await Task.sleep(nanoseconds: 80_000_000)
        let bytesAfter4k = chunkCollector.withLock {
            $0.filter { $0.streamId == streamId }.reduce(0) { $0 + $1.chunk.count }
        }
        XCTAssertLessThanOrEqual(bytesAfter4k, 4096)
        XCTAssertGreaterThan(bytesAfter4k, 0)

        try client.grantReadCredits(streamId: streamId, additionalBytes: 12_288)
        try await Task.sleep(nanoseconds: 80_000_000)
        let bytesAfter16k = chunkCollector.withLock {
            $0.filter { $0.streamId == streamId }.reduce(0) { $0 + $1.chunk.count }
        }
        XCTAssertLessThanOrEqual(bytesAfter16k, 16_384)

        // Grant the rest and wait for streamClosed(.ok)
        try client.grantReadCredits(streamId: streamId, additionalBytes: 128 * 1024)
        for _ in 0..<200 {
            if closedCollector.withLock({ $0.contains(where: { $0.streamId == streamId }) }) { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        let closed = try XCTUnwrap(closedCollector.withLock { $0.first(where: { $0.streamId == streamId }) })
        XCTAssertEqual(closed.status, .ok)

        var assembled: [UInt8] = []
        for ev in chunkCollector.withLock({ $0.filter { $0.streamId == streamId } }) {
            assembled.append(contentsOf: ev.chunk)
        }
        XCTAssertEqual(assembled.count, 64 * 1024)
        for i in 0..<assembled.count {
            if assembled[i] != UInt8(i & 0xFF) {
                XCTFail("Byte mismatch at offset \(i)")
                break
            }
        }

        // Mid-stream cancelStream cleans up promptly
        let slowId = try client.openStream(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/slow-stream", timeoutMs: 10_000),
            initialReadCredits: 1024
        )
        try await Task.sleep(nanoseconds: 60_000_000)
        try client.cancelStream(slowId)
        for _ in 0..<100 {
            if closedCollector.withLock({ $0.contains(where: { $0.streamId == slowId }) }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let slowClosed = try XCTUnwrap(closedCollector.withLock { $0.first(where: { $0.streamId == slowId }) })
        XCTAssertEqual(slowClosed.status, .cancelled)
        // The end may cross a grant or a cancellation on its way, so neither is an error.
        try client.grantReadCredits(streamId: slowId, additionalBytes: 1024)
        try client.cancelStream(slowId)
        for unknown in [0, slowId + 1] {
            XCTAssertThrowsError(try client.grantReadCredits(streamId: unknown, additionalBytes: 1)) { err in
                XCTAssertEqual(err as? DirectError, .status(ModStatus.notFound.rawValue))
            }
            XCTAssertThrowsError(try client.cancelStream(unknown))
        }
    }

    func testStreamingFileMultipartAndPushStreamUploads() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeTestSessionConfig())

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-upload-tests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        // 1. Streaming File upload (full + slice)
        let fileUrl = tempDir.appendingPathComponent("payload.bin")
        var fileBytes = [UInt8](repeating: 0, count: 128 * 1024)
        for i in 0..<fileBytes.count { fileBytes[i] = UInt8((i &* 13 &+ 5) & 0xFF) }
        try Data(fileBytes).write(to: fileUrl)

        let sliceResp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .post,
                url: "\(server.baseURL)/echo",
                timeoutMs: 10_000,
                bodySource: .file(path: fileUrl.path, offset: 1024, length: 4096)
            )
        )
        XCTAssertEqual(sliceResp.status, 200)
        XCTAssertEqual(sliceResp.body, Array(fileBytes[1024..<(1024 + 4096)]))

        // 2. Lazy disk-backed Multipart upload (inline field + disk file part)
        let mpResp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .post,
                url: "\(server.baseURL)/echo",
                timeoutMs: 10_000,
                bodySource: .multipart(
                    boundary: "NVTestBoundary123",
                    parts: [
                        HttpMultipartPart(
                            name: "title",
                            source: .bytes(Array("hello-multipart".utf8))
                        ),
                        HttpMultipartPart(
                            name: "attachment",
                            filename: "slice.bin",
                            contentType: "application/octet-stream",
                            source: .file(path: fileUrl.path, offset: 0, length: 2048)
                        ),
                    ]
                )
            )
        )
        XCTAssertEqual(mpResp.status, 200)
        let mpText = String(decoding: mpResp.body, as: UTF8.self)
        XCTAssertTrue(mpText.contains("--NVTestBoundary123\r\n"))
        XCTAssertTrue(mpText.contains("name=\"title\"\r\n\r\nhello-multipart\r\n"))
        XCTAssertTrue(mpText.contains("filename=\"slice.bin\""))
        XCTAssertTrue(mpText.contains("--NVTestBoundary123--\r\n"))

        // 3. Push stream upload via writeStreamChunk
        let chunks = NvLockedState<[UInt8]>([])
        let closed = NvLockedState<HttpStreamClosedEvent?>(nil)
        let cTask = Task {
            for try await ev in client.streamChunk {
                chunks.withLock { $0.append(contentsOf: ev.chunk) }
            }
        }
        let dTask = Task {
            for try await ev in client.streamClosed {
                closed.withLock { $0 = ev }
            }
        }
        defer { cTask.cancel(); dTask.cancel() }
        try await Task.sleep(nanoseconds: 30_000_000)

        let pushId = try client.openStream(
            sessionId: sid,
            req: HttpRequest(
                method: .post,
                url: "\(server.baseURL)/echo",
                timeoutMs: 10_000,
                bodySource: .stream
            ),
            initialReadCredits: 65_536
        )
        try await client.writeStreamChunk(streamId: pushId, data: Array("chunk-1|".utf8), eof: false)
        try await client.writeStreamChunk(streamId: pushId, data: "chunk-2|", eof: false)
        try await client.writeStreamChunk(streamId: pushId, data: Array("chunk-3".utf8), eof: true)

        for _ in 0..<200 {
            if closed.withLock({ $0?.streamId == pushId }) { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertEqual(closed.withLock({ $0?.status }), .ok)
        XCTAssertEqual(String(decoding: chunks.withLock({ $0 }), as: UTF8.self), "chunk-1|chunk-2|chunk-3")
    }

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

        // 4. Pause producing Apple resumeData plist + Resume completing identically via Range/206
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
        let tokenBytes = try XCTUnwrap(resumeToken, "Expected Apple URLSession resumeData plist bytes")
        XCTAssertFalse(tokenBytes.isEmpty)
        // Verify token is a valid Apple property list
        let plistObj = try PropertyListSerialization.propertyList(from: Data(tokenBytes), format: nil)
        XCTAssertTrue(plistObj is NSDictionary, "Expected Apple resumeData plist dictionary")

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

    func testCacheCookiesAndBeacon() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let sid = try client.createSession(makeTestSessionConfig())
        let otherSid = try client.createSession(makeTestSessionConfig())

        // 1. URLCache hit/miss + clearCache
        let c1 = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cacheable", timeoutMs: 5_000)
        )
        XCTAssertEqual(c1.status, 200)
        XCTAssertEqual(server.cacheHitCount, 1)

        let c2 = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cacheable", timeoutMs: 5_000)
        )
        XCTAssertEqual(c2.body, c1.body)
        XCTAssertEqual(server.cacheHitCount, 1, "Second request should be served from URLCache")
        XCTAssertEqual(c2.metrics?.fromCache, true)

        try client.clearCache(sid)
        let c3 = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cacheable", timeoutMs: 5_000)
        )
        XCTAssertEqual(server.cacheHitCount, 2, "clearCache should force a network fetch")
        XCTAssertNotEqual(c3.body, c1.body)

        // 2. Isolated HTTPCookieStorage setCookie / getCookies / clearCookies
        try client.setCookie(
            sessionId: sid,
            url: "\(server.baseURL)/cookies",
            cookie: HttpCookie(name: "nv_sid", value: "abc123", path: "/", sameSite: .lax)
        )
        let cookies = try client.getCookies(sessionId: sid, url: "\(server.baseURL)/cookies")
        XCTAssertTrue(cookies.contains(where: { $0.name == "nv_sid" && $0.value == "abc123" }))
        // Isolated session must NOT see session `sid`'s cookies
        let otherCookies = try client.getCookies(sessionId: otherSid, url: "\(server.baseURL)/cookies")
        XCTAssertFalse(otherCookies.contains(where: { $0.name == "nv_sid" }))

        let cookieEcho = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cookies", timeoutMs: 5_000)
        )
        XCTAssertTrue(String(decoding: cookieEcho.body, as: UTF8.self).contains("nv_sid=abc123"))

        try client.clearCookies(sid)
        XCTAssertTrue(try client.getCookies(sessionId: sid, url: "\(server.baseURL)/cookies").isEmpty)

        // 3. sendBeacon accepts small payload and rejects oversized payload
        let accepted = try client.sendBeacon(
            sessionId: sid,
            req: HttpRequest(
                method: .post,
                url: "\(server.baseURL)/beacon",
                body: Array("telemetry-ping".utf8)
            )
        )
        XCTAssertTrue(accepted)
        for _ in 0..<100 {
            if !server.receivedBeacons.isEmpty { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertEqual(server.receivedBeacons.first, Data("telemetry-ping".utf8))

        XCTAssertThrowsError(try client.sendBeacon(
            sessionId: sid,
            req: HttpRequest(
                method: .post,
                url: "\(server.baseURL)/beacon",
                body: [UInt8](repeating: 0x42, count: NvHttpPolicy.maxBeaconBytes + 1)
            )
        )) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
    }

    func testInteractiveBasicAuthChallengeAndCancel() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeTestSessionConfig())

        let seenChallenge = NvLockedState<AuthChallenge?>(nil)
        let authTask = Task {
            for try await ev in client.authChallenge {
                seenChallenge.withLock { $0 = ev.challenge }
                try? client.respondAuthChallenge(
                    challengeId: ev.challenge.challengeId,
                    decision: AuthChallengeDecision(
                        decision: .useCredential,
                        username: "alice",
                        password: "s3cr3t"
                    )
                )
            }
        }
        defer { authTask.cancel() }
        try await Task.sleep(nanoseconds: 30_000_000)

        let resp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/protected", timeoutMs: 5_000)
        )
        XCTAssertEqual(resp.status, 200)
        XCTAssertEqual(String(decoding: resp.body, as: UTF8.self), "secret-unlocked")
        let ch = try XCTUnwrap(seenChallenge.withLock { $0 })
        XCTAssertEqual(ch.kind, .basic)
        XCTAssertEqual(ch.realm, "nv-test")
    }

    func testSpkiPinExtractionAndVerificationWithRealX509Cert() throws {
        // Generate a real self-signed EC P-256 certificate via openssl and compare SPKI SHA-256
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-spki-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let keyPath = tempDir.appendingPathComponent("key.pem").path
        let certPemPath = tempDir.appendingPathComponent("cert.pem").path
        let certDerPath = tempDir.appendingPathComponent("cert.der").path
        let spkiHashPath = tempDir.appendingPathComponent("spki.sha256").path

        let script = """
        openssl ecparam -name prime256v1 -genkey -noout -out "\(keyPath)" && \
        openssl req -new -x509 -key "\(keyPath)" -out "\(certPemPath)" -days 1 \
          -subj "/CN=pin-test.example.com" \
          -addext "subjectAltName=DNS:pin-test.example.com" \
          -addext "basicConstraints=critical,CA:TRUE" \
          -addext "keyUsage=critical,digitalSignature,keyCertSign" \
          -addext "extendedKeyUsage=serverAuth" && \
        openssl x509 -in "\(certPemPath)" -outform der -out "\(certDerPath)" && \
        openssl x509 -in "\(certPemPath)" -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary > "\(spkiHashPath)"
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/sh")
        proc.arguments = ["-c", script]
        try proc.run()
        proc.waitUntilExit()
        guard proc.terminationStatus == 0 else {
            throw XCTSkip("openssl unavailable for X.509 SPKI pin generation")
        }

        let derBytes = Array(try Data(contentsOf: URL(fileURLWithPath: certDerPath)))
        let pemBytes = Array(try Data(contentsOf: URL(fileURLWithPath: certPemPath)))
        let expectedHash = Array(try Data(contentsOf: URL(fileURLWithPath: spkiHashPath)))
        XCTAssertEqual(expectedHash.count, 32)

        // 1. Pure DER SPKI extraction matches openssl byte-for-byte
        let extractedFromDer = try XCTUnwrap(AppleTlsTrust.spkiSha256(certificateDer: derBytes))
        XCTAssertEqual(extractedFromDer, expectedHash)

        // 2. SecCertificate extraction & PEM decoding match byte-for-byte
        let decodedCerts = AppleTlsTrust.decodePemCertificates([pemBytes])
        XCTAssertEqual(decodedCerts.count, 1)
        let extractedFromSecCert = try XCTUnwrap(AppleTlsTrust.spkiSha256(certificate: decodedCerts[0]))
        XCTAssertEqual(extractedFromSecCert, expectedHash)

        // 3. Pin verification passes for valid pin & subdomain rules, rejects mismatch
        let exactRule = HttpHostPin(host: "pin-test.example.com", spkiSha256Pins: [expectedHash], includeSubdomains: false)
        let subRule = HttpHostPin(host: "example.com", spkiSha256Pins: [expectedHash], includeSubdomains: true)
        let badRule = HttpHostPin(host: "pin-test.example.com", spkiSha256Pins: [[UInt8](repeating: 0x11, count: 32)], includeSubdomains: false)

        XCTAssertTrue(AppleTlsTrust.verifyPins(chainSpkiDigests: [extractedFromSecCert], host: "pin-test.example.com", pins: [exactRule]))
        XCTAssertTrue(AppleTlsTrust.verifyPins(chainSpkiDigests: [extractedFromSecCert], host: "api.example.com", pins: [subRule]))
        XCTAssertFalse(AppleTlsTrust.verifyPins(chainSpkiDigests: [extractedFromSecCert], host: "pin-test.example.com", pins: [badRule]))
        XCTAssertFalse(AppleTlsTrust.hostMatchesPin(host: "sub.pin-test.example.com", rule: exactRule))

        // 4. SecTrust evaluation with extraCaPem + valid pin passes, invalid pin rejects
        var trustRef: SecTrust?
        let policy = SecPolicyCreateSSL(true, "pin-test.example.com" as CFString)
        let status = SecTrustCreateWithCertificates(decodedCerts as CFArray, policy, &trustRef)
        XCTAssertEqual(status, errSecSuccess)
        let trust = try XCTUnwrap(trustRef)

        let validTls = HttpTlsConfig(
            minVersion: .tls12,
            maxVersion: .tls13,
            spkiSha256Pins: [exactRule],
            extraCaPem: [pemBytes]
        )
        XCTAssertTrue(AppleTlsTrust.verifyServerTrust(trust, host: "pin-test.example.com", tlsConfig: validTls))

        let invalidTls = HttpTlsConfig(
            minVersion: .tls12,
            maxVersion: .tls13,
            spkiSha256Pins: [badRule],
            extraCaPem: [pemBytes]
        )
        XCTAssertFalse(AppleTlsTrust.verifyServerTrust(trust, host: "pin-test.example.com", tlsConfig: invalidTls))
    }
}
