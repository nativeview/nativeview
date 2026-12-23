import Foundation
import NativeViewHost
import NativeViewHttpDirect
import Security
import XCTest

final class AppleUrlSessionEdgeCaseTests: XCTestCase {
    private func makeConfig(
        schemePolicy: HttpSchemePolicy = .httpAndHttps,
        cache: HttpCacheConfig = HttpCacheConfig(
            policy: .useProtocol,
            memoryCapacityBytes: 4 * 1024 * 1024,
            diskCapacityBytes: 0,
            diskPath: nil
        ),
        cookies: HttpCookieConfig = HttpCookieConfig(mode: .ephemeral, storagePath: nil)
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
            redirectPolicy: .follow(maxHops: 5),
            defaultHeaders: [],
            userAgent: nil,
            tracePropagation: .disabled,
            backgroundSessionId: nil
        )
    }

    func testAuthChallengeCancelRejectsRequestCleanly() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeConfig())

        let authTask = Task {
            for try await ev in client.authChallenge {
                try? client.respondAuthChallenge(
                    challengeId: ev.challenge.challengeId,
                    decision: AuthChallengeDecision(decision: .cancelProtectionSpace)
                )
            }
        }
        defer { authTask.cancel() }
        try await Task.sleep(nanoseconds: 30_000_000)

        do {
            _ = try await client.sendWithSession(
                sessionId: sid,
                req: HttpRequest(method: .get, url: "\(server.baseURL)/protected", timeoutMs: 5_000)
            )
            XCTFail("Expected cancelled auth challenge to fail")
        } catch let err as DirectError {
            XCTAssertEqual(err, .status(ModStatus.cancelled.rawValue))
        }
    }

    func testPersistentCookiesSurviveSessionRestartAndHttpsOnlyBlocksHttp() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-cookies-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let cookieFile = tempDir.appendingPathComponent("jar.plist").path

        let sid1 = try client.createSession(makeConfig(
            cookies: HttpCookieConfig(mode: .persistent, storagePath: cookieFile)
        ))
        try client.setCookie(
            sessionId: sid1,
            url: "\(server.baseURL)/cookies",
            cookie: HttpCookie(
                name: "persist_token",
                value: "xyz789",
                path: "/",
                maxAgeSecs: 3600,
                sameSite: .strict
            )
        )
        try client.closeSession(sid1)

        // New session pointing at same cookie jar restores persisted cookies
        let sid2 = try client.createSession(makeConfig(
            cookies: HttpCookieConfig(mode: .persistent, storagePath: cookieFile)
        ))
        let restored = try client.getCookies(sessionId: sid2, url: "\(server.baseURL)/cookies")
        XCTAssertTrue(restored.contains(where: { $0.name == "persist_token" && $0.value == "xyz789" }))

        // HttpsOnly blocks plain http:// immediately with permissionDenied
        let httpsSid = try client.createSession(makeConfig(schemePolicy: .httpsOnly))
        do {
            _ = try await client.sendWithSession(
                sessionId: httpsSid,
                req: HttpRequest(method: .get, url: "\(server.baseURL)/keepalive", timeoutMs: 5_000)
            )
            XCTFail("Expected httpsOnly to block http:// URL")
        } catch let err as DirectError {
            XCTAssertEqual(err, .status(ModStatus.permissionDenied.rawValue))
        }
    }

    func testNoStoreCacheAndReturnCacheDontLoadMiss() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)

        let noStoreSid = try client.createSession(makeConfig(
            cache: HttpCacheConfig(
                policy: .noStore,
                memoryCapacityBytes: 4 * 1024 * 1024,
                diskCapacityBytes: 0,
                diskPath: nil
            )
        ))
        _ = try await client.sendWithSession(
            sessionId: noStoreSid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cacheable", timeoutMs: 5_000)
        )
        _ = try await client.sendWithSession(
            sessionId: noStoreSid,
            req: HttpRequest(method: .get, url: "\(server.baseURL)/cacheable", timeoutMs: 5_000)
        )
        XCTAssertEqual(server.cacheHitCount, 2, "noStore must never serve from cache")

        // returnCacheDontLoad on cold cache fails without touching network
        let cacheSid = try client.createSession(makeConfig())
        do {
            _ = try await client.sendWithSession(
                sessionId: cacheSid,
                req: HttpRequest(
                    method: .get,
                    url: "\(server.baseURL)/cacheable",
                    timeoutMs: 5_000,
                    cachePolicyOverride: .returnCacheDontLoad
                )
            )
            XCTFail("Expected cache miss under returnCacheDontLoad to fail")
        } catch is DirectError {
            XCTAssertEqual(server.cacheHitCount, 2)
        }
    }

    func testStartUploadFileAndMultipartWithProgressAndMaxResponseBytes() async throws {
        let server = try TestLoopbackServer()
        defer { server.stop() }
        let engine = AppleUrlSessionEngine()
        defer { engine.shutdown() }
        let client = HttpClient(transport: engine)
        let sid = try client.createSession(makeConfig())

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-ul-edge-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let fileUrl = tempDir.appendingPathComponent("upload.bin")
        try Data(repeating: 0x5A, count: 96 * 1024).write(to: fileUrl)

        let states = NvLockedState<[TransferStateEvent]>([])
        let sTask = Task {
            for try await ev in client.transferState { states.withLock { $0.append(ev.event) } }
        }
        defer { sTask.cancel() }
        try await Task.sleep(nanoseconds: 30_000_000)

        let ul1 = try client.startUpload(
            sessionId: sid,
            req: UploadRequest(
                url: "\(server.baseURL)/echo",
                method: .put,
                body: .file(path: fileUrl.path, offset: 0, length: nil),
                mode: .foreground
            )
        )
        let ul2 = try client.startUpload(
            sessionId: sid,
            req: UploadRequest(
                url: "\(server.baseURL)/echo",
                method: .post,
                body: .multipart(
                    boundary: nil,
                    parts: [
                        HttpMultipartPart(
                            name: "bin",
                            filename: "upload.bin",
                            contentType: "application/octet-stream",
                            source: .file(path: fileUrl.path, offset: 0, length: 4096)
                        ),
                    ]
                ),
                mode: .foreground
            )
        )

        for _ in 0..<200 {
            let doneCount = states.withLock {
                $0.filter { ($0.transferId == ul1 || $0.transferId == ul2) && $0.state == .completed }.count
            }
            if doneCount == 2 { break }
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertTrue(states.withLock { $0.contains(where: { $0.transferId == ul1 && $0.state == .completed && $0.statusCode == 200 }) })
        XCTAssertTrue(states.withLock { $0.contains(where: { $0.transferId == ul2 && $0.state == .completed && $0.statusCode == 200 }) })

        // Custom method (OPTIONS) + maxResponseBytes enforcement
        let optResp = try await client.sendWithSession(
            sessionId: sid,
            req: HttpRequest(
                method: .get,
                url: "\(server.baseURL)/keepalive",
                timeoutMs: 5_000,
                customMethod: "OPTIONS"
            )
        )
        XCTAssertEqual(optResp.status, 200)
        XCTAssertTrue(String(decoding: optResp.body, as: UTF8.self).hasPrefix("ok-OPTIONS-"))

        do {
            _ = try await client.sendWithSession(
                sessionId: sid,
                req: HttpRequest(
                    method: .get,
                    url: "\(server.baseURL)/download",
                    timeoutMs: 5_000,
                    maxResponseBytes: 128
                )
            )
            XCTFail("Expected response exceeding maxResponseBytes to fail")
        } catch let err as DirectError {
            XCTAssertEqual(err, .status(ModStatus.invalidArg.rawValue))
        }
    }

    func testSpkiPinExtractionWorksForRsa2048Cert() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-http-rsa-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let keyPath = tempDir.appendingPathComponent("rsa.key").path
        let certPemPath = tempDir.appendingPathComponent("rsa.pem").path
        let spkiHashPath = tempDir.appendingPathComponent("rsa.sha256").path

        let script = """
        openssl genrsa -out "\(keyPath)" 2048 2>/dev/null && \
        openssl req -new -x509 -key "\(keyPath)" -out "\(certPemPath)" -days 1 \
          -subj "/CN=rsa-pin.example.com" \
          -addext "subjectAltName=DNS:rsa-pin.example.com" && \
        openssl x509 -in "\(certPemPath)" -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary > "\(spkiHashPath)"
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/bin/sh")
        proc.arguments = ["-c", script]
        try proc.run()
        proc.waitUntilExit()
        guard proc.terminationStatus == 0 else {
            throw XCTSkip("openssl unavailable")
        }

        let pemBytes = Array(try Data(contentsOf: URL(fileURLWithPath: certPemPath)))
        let expected = Array(try Data(contentsOf: URL(fileURLWithPath: spkiHashPath)))
        let certs = AppleTlsTrust.decodePemCertificates([pemBytes])
        XCTAssertEqual(certs.count, 1)
        XCTAssertEqual(AppleTlsTrust.spkiSha256(certificate: certs[0]), expected)
    }
}
