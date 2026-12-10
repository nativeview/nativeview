import Foundation
@testable import NativeViewNotificationsExtensionApple
import UserNotifications
import XCTest

/// Serves canned HTTPS responses in chunks; `hang` never finishes (expiry tests).
private final class MockMediaProtocol: URLProtocol, @unchecked Sendable {
    struct Reply: Sendable {
        var status = 200
        var mime: String?
        var body = Data()
        var declaredLength: Int?
        var hang = false
        var redirect: String?
    }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var replies: [String: Reply] = [:]
    nonisolated(unsafe) private static var started: [String] = []

    static func serve(_ url: String, _ reply: Reply) {
        lock.withLock { replies[url] = reply }
    }

    static var startedURLs: [String] {
        lock.withLock { started }
    }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let key = request.url?.absoluteString ?? ""
        let reply: Reply? = Self.lock.withLock {
            Self.started.append(key)
            return Self.replies[key]
        }
        guard let reply, let url = request.url else {
            client?.urlProtocol(self, didFailWithError: URLError(.fileDoesNotExist))
            return
        }
        var headers: [String: String] = [:]
        if let mime = reply.mime { headers["Content-Type"] = mime }
        if let len = reply.declaredLength { headers["Content-Length"] = String(len) }
        if let target = reply.redirect, let next = URL(string: target) {
            let redirect = HTTPURLResponse(url: url, statusCode: 302, httpVersion: "HTTP/1.1", headerFields: ["Location": target])!
            client?.urlProtocol(self, wasRedirectedTo: URLRequest(url: next), redirectResponse: redirect)
            return
        }
        let response = HTTPURLResponse(url: url, statusCode: reply.status, httpVersion: "HTTP/1.1", headerFields: headers)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        if reply.hang { return }
        var offset = 0
        while offset < reply.body.count {
            let end = min(offset + 1024, reply.body.count)
            client?.urlProtocol(self, didLoad: reply.body.subdata(in: offset..<end))
            offset = end
        }
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

private let pngBytes: [UInt8] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
]

private struct DecryptingMutator: NvNotificationPayloadMutator {
    func mutate(_ content: UNMutableNotificationContent, request: UNNotificationRequest) async throws {
        guard let cipher = content.userInfo["cipher"] as? String else { throw URLError(.cannotDecodeContentData) }
        content.body = String(cipher.reversed())
    }
}

/// Test subclass injecting the mock protocol, limits, mutator, and App Group suite.
private final class TestHandler: NvNotificationServiceHandler, @unchecked Sendable {
    var maxBytes: Int64 = 10 * 1024 * 1024
    var testMutator: (any NvNotificationPayloadMutator)?
    var suite: String?
    var bumpBadge = false

    override var maxAttachmentBytes: Int64 { maxBytes }
    override var mutator: (any NvNotificationPayloadMutator)? { testMutator }
    override var appGroupIdentifier: String? { suite }
    override var incrementsUnreadBadge: Bool { bumpBadge }
    override var downloadConfiguration: URLSessionConfiguration {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockMediaProtocol.self]
        return config
    }
}

private final class Delivered: @unchecked Sendable {
    let lock = NSLock()
    var contents: [UNNotificationContent] = []
}

/// macOS hands out a Group Container path even without the entitlement, so suite-based stores are
/// file-backed in tests too; remove both possible backings.
private func removeSuite(_ suite: String) {
    UserDefaults().removePersistentDomain(forName: suite)
    if let dir = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: suite) {
        try? FileManager.default.removeItem(at: dir)
    }
}

private func mockConfig() -> URLSessionConfiguration {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [MockMediaProtocol.self]
    return config
}

final class NotificationServiceExtensionTests: XCTestCase {
    private func request(_ userInfo: [AnyHashable: Any], body: String = "Hello") -> UNNotificationRequest {
        let content = UNMutableNotificationContent()
        content.title = "Inbox"
        content.body = body
        content.userInfo = userInfo
        return UNNotificationRequest(identifier: "push-\(UUID().uuidString.prefix(8))", content: content, trigger: nil)
    }

    private func run(_ handler: TestHandler, _ req: UNNotificationRequest, expire: Bool = false) -> [UNNotificationContent] {
        let delivered = Delivered()
        let done = expectation(description: "content delivered")
        handler.didReceive(req) { content in
            delivered.lock.withLock { delivered.contents.append(content) }
            done.fulfill()
        }
        if expire {
            Thread.sleep(forTimeInterval: 0.2)
            handler.serviceExtensionTimeWillExpire()
        }
        wait(for: [done], timeout: 5)
        Thread.sleep(forTimeInterval: 0.2) // a second (buggy) delivery would land here
        return delivered.lock.withLock { delivered.contents }
    }

    func testStreamsHttpsImageIntoAttachment() throws {
        let url = "https://media.example/\(UUID().uuidString).png"
        MockMediaProtocol.serve(url, .init(mime: "image/png", body: Data(pngBytes)))
        let out = run(TestHandler(), request(["image_url": url]))
        XCTAssertEqual(out.count, 1)
        let attachment = try XCTUnwrap(out[0].attachments.first)
        XCTAssertEqual(attachment.identifier, "nv.media")
        XCTAssertEqual(attachment.url.pathExtension, "png")
        XCTAssertEqual(out[0].body, "Hello")
    }

    func testAttachmentKeysAreSearchedInOrderAndInsideNvData() throws {
        let first = "https://media.example/\(UUID().uuidString).png"
        MockMediaProtocol.serve(first, .init(mime: "image/png", body: Data(pngBytes)))
        let out = run(TestHandler(), request(["nv_data": ["nv_attachment_url": first], "image_url": "https://unused.example/x"]))
        XCTAssertEqual(out.first?.attachments.count, 1)
        XCTAssertFalse(MockMediaProtocol.startedURLs.contains("https://unused.example/x"))
    }

    func testRejectsPlainHttpWithoutNetworkAccess() {
        let url = "http://media.example/\(UUID().uuidString).png"
        MockMediaProtocol.serve(url, .init(mime: "image/png", body: Data(pngBytes)))
        let out = run(TestHandler(), request(["attachment_url": url]))
        XCTAssertEqual(out.count, 1)
        XCTAssertTrue(out[0].attachments.isEmpty)
        XCTAssertFalse(MockMediaProtocol.startedURLs.contains(url))
    }

    func testRejectsOversizedMediaWhileStreaming() async {
        let url = "https://media.example/\(UUID().uuidString).png"
        MockMediaProtocol.serve(url, .init(mime: "image/png", body: Data(pngBytes + [UInt8](repeating: 0, count: 8192))))
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockMediaProtocol.self]
        do {
            _ = try await NvMediaDownloader(configuration: config, maxBytes: 4096).download(URL(string: url)!)
            XCTFail("expected tooLarge")
        } catch {
            XCTAssertEqual(error as? NvMediaDownloadError, .tooLarge)
        }
        let handler = TestHandler()
        handler.maxBytes = 4096
        XCTAssertEqual(run(handler, request(["image_url": url])).first?.attachments.count, 0)
    }

    func testRejectsBadStatusAndTypeMismatch() async {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MockMediaProtocol.self]
        let cases: [(MockMediaProtocol.Reply, NvMediaDownloadError)] = [
            (.init(status: 404, mime: "image/png", body: Data(pngBytes)), .httpStatus(404)),
            (.init(mime: "image/jpeg", body: Data(pngBytes)), .unsupportedType("image/jpeg")),
            (.init(mime: "text/html", body: Data(pngBytes)), .unsupportedType("text/html")),
            (.init(mime: "image/png", body: Data("<html>".utf8)), .unsupportedType("image/png")),
        ]
        for (reply, expected) in cases {
            let url = "https://media.example/\(UUID().uuidString)"
            MockMediaProtocol.serve(url, reply)
            do {
                _ = try await NvMediaDownloader(configuration: config, maxBytes: 1 << 20).download(URL(string: url)!)
                XCTFail("expected \(expected)")
            } catch {
                XCTAssertEqual(error as? NvMediaDownloadError, expected)
            }
        }
    }

    func testSniffsSupportedContainers() {
        XCTAssertEqual(NvSniffedMedia.sniff([0xFF, 0xD8, 0xFF, 0xE0], declared: "image/jpeg")?.fileExtension, "jpg")
        XCTAssertEqual(NvSniffedMedia.sniff(Array("GIF89a".utf8), declared: "IMAGE/GIF")?.fileExtension, "gif")
        XCTAssertEqual(NvSniffedMedia.sniff(Array("ID3\u{3}".utf8), declared: "audio/mpeg")?.family, "audio")
        let mp4 = [0, 0, 0, 0x18] + Array("ftypisom".utf8)
        XCTAssertEqual(NvSniffedMedia.sniff(mp4, declared: "video/mp4")?.fileExtension, "mp4")
        XCTAssertEqual(NvSniffedMedia.sniff(mp4, declared: "audio/mp4")?.fileExtension, "m4a")
        XCTAssertNil(NvSniffedMedia.sniff(mp4, declared: "image/png"))
        XCTAssertNil(NvSniffedMedia.sniff([0xFF, 0xD8, 0xFF], declared: nil))
        XCTAssertNil(NvSniffedMedia.sniff(Array("RIFF....WAVE".utf8), declared: "video/mp4"))
    }

    func testMutatorRewritesContentAndFailureDeliversOriginal() {
        let handler = TestHandler()
        handler.testMutator = DecryptingMutator()
        XCTAssertEqual(run(handler, request(["cipher": "terces"], body: "Encrypted")).first?.body, "secret")
        XCTAssertEqual(run(handler, request([:], body: "Encrypted")).first?.body, "Encrypted")
    }

    func testAppGroupStoreBadgeAndBoundedReceiptRing() throws {
        let suite = "nv.tests.\(UUID().uuidString)"
        defer { removeSuite(suite) }
        let store = try XCTUnwrap(NvNotificationAppGroupStore(suiteName: suite))
        XCTAssertEqual(store.unreadCount, 0)
        XCTAssertEqual(store.incrementUnread(), 1)
        XCTAssertEqual(store.incrementUnread(by: 4), 5)
        XCTAssertEqual(store.incrementUnread(by: -9), 0)
        store.setUnreadCount(-3)
        XCTAssertEqual(store.unreadCount, 0)
        for i in 0..<(NvNotificationAppGroupStore.maxReceipts + 6) {
            store.appendReceipt(NvNotificationReceipt(id: "r\(i)", title: "T\(i)", receivedUnixMs: Int64(i)))
        }
        let receipts = store.receipts()
        XCTAssertEqual(receipts.count, NvNotificationAppGroupStore.maxReceipts)
        XCTAssertEqual(receipts.first?.id, "r6")
        XCTAssertEqual(receipts.last?.id, "r69")
        XCTAssertEqual(store.drainReceipts().count, NvNotificationAppGroupStore.maxReceipts)
        XCTAssertTrue(store.receipts().isEmpty)

        let handler = TestHandler()
        handler.suite = suite
        handler.bumpBadge = true
        XCTAssertEqual(run(handler, request([:])).first?.badge, 1)
        XCTAssertEqual(run(handler, request([:])).first?.badge, 2)
        XCTAssertEqual(store.receipts().map(\.title), ["Inbox", "Inbox"])
    }

    func testConcurrentUnreadIncrementsAreNotLost() throws {
        let suite = "nv.tests.\(UUID().uuidString)"
        defer { removeSuite(suite) }
        let store = try XCTUnwrap(NvNotificationAppGroupStore(suiteName: suite))
        DispatchQueue.concurrentPerform(iterations: 200) { _ in store.incrementUnread() }
        XCTAssertEqual(store.unreadCount, 200)
    }

    func testTimeWillExpireCancelsDownloadAndDeliversBestAttemptOnce() {
        let url = "https://media.example/\(UUID().uuidString).png"
        MockMediaProtocol.serve(url, .init(mime: "image/png", hang: true))
        let handler = TestHandler()
        handler.testMutator = DecryptingMutator()
        let out = run(handler, request(["cipher": "olleh", "image_url": url], body: "Encrypted"), expire: true)
        XCTAssertEqual(out.count, 1, "content handler must run exactly once")
        XCTAssertEqual(out.first?.body, "hello", "best attempt keeps the mutation")
        XCTAssertTrue(out.first?.attachments.isEmpty ?? false)
        XCTAssertTrue(MockMediaProtocol.startedURLs.contains(url))
    }

    func testPrivateAndLocalHostsAreRejectedBeforeAnyRequest() async {
        let blocked = [
            "https://127.0.0.1/a.png", "https://10.1.2.3/a.png", "https://169.254.169.254/latest",
            "https://172.16.0.1/a.png", "https://192.168.1.1/a.png", "https://100.64.0.1/a.png",
            "https://[::1]/a.png", "https://[fe80::1]/a.png", "https://[fd00::1]/a.png",
            "https://[::ffff:127.0.0.1]/a.png", "https://localhost/a.png", "https://printer.local/a.png",
            "https://metadata.internal/a.png", "https://2130706433/a.png", "https://0x7f.1/a.png",
        ]
        for raw in blocked {
            MockMediaProtocol.serve(raw, .init(mime: "image/png", body: Data(pngBytes)))
            do {
                _ = try await NvMediaDownloader(configuration: mockConfig(), maxBytes: 1 << 20).download(URL(string: raw)!)
                XCTFail("expected blockedHost for \(raw)")
            } catch {
                XCTAssertEqual(error as? NvMediaDownloadError, .blockedHost, raw)
            }
            XCTAssertFalse(MockMediaProtocol.startedURLs.contains(raw), raw)
        }
        // Explicit test opt-in reaches a local mock server.
        let local = "https://127.0.0.1/\(UUID().uuidString).png"
        MockMediaProtocol.serve(local, .init(mime: "image/png", body: Data(pngBytes)))
        let ok = try? await NvMediaDownloader(configuration: mockConfig(), maxBytes: 1 << 20, allowLoopbackForTesting: true)
            .download(URL(string: local)!)
        XCTAssertEqual(ok?.1.fileExtension, "png")
        ok.map { try? FileManager.default.removeItem(at: $0.0) }
    }

    func testRedirectsAreCheckedAndCapped() async {
        let toPrivate = "https://media.example/\(UUID().uuidString)"
        MockMediaProtocol.serve(toPrivate, .init(redirect: "https://169.254.169.254/latest/meta-data"))
        do {
            _ = try await NvMediaDownloader(configuration: mockConfig(), maxBytes: 1 << 20).download(URL(string: toPrivate)!)
            XCTFail("expected blockedHost")
        } catch {
            XCTAssertEqual(error as? NvMediaDownloadError, .blockedHost)
        }
        let chain = (0...NvMediaDownloader.maxRedirects + 1).map { "https://media.example/hop-\(UUID().uuidString)-\($0)" }
        for (i, url) in chain.enumerated() {
            MockMediaProtocol.serve(url, i + 1 < chain.count ? .init(redirect: chain[i + 1]) : .init(mime: "image/png", body: Data(pngBytes)))
        }
        do {
            _ = try await NvMediaDownloader(configuration: mockConfig(), maxBytes: 1 << 20).download(URL(string: chain[0])!)
            XCTFail("expected tooManyRedirects")
        } catch {
            XCTAssertEqual(error as? NvMediaDownloadError, .tooManyRedirects)
        }
    }

    func testContentTypeHeaderIsRequiredAndExact() async {
        let cases: [(String?, [UInt8])] = [(nil, pngBytes), ("audio/x-made-up", [0x49, 0x44, 0x33, 0x04]), ("image/jpg", [0xFF, 0xD8, 0xFF])]
        for (mime, body) in cases {
            let url = "https://media.example/\(UUID().uuidString)"
            MockMediaProtocol.serve(url, .init(mime: mime, body: Data(body)))
            do {
                _ = try await NvMediaDownloader(configuration: mockConfig(), maxBytes: 1 << 20).download(URL(string: url)!)
                XCTFail("expected unsupportedType for \(String(describing: mime))")
            } catch {
                XCTAssertEqual(error as? NvMediaDownloadError, .unsupportedType(mime))
            }
        }
        // Reserved MPEG version / layer bits are not MP3 frames.
        XCTAssertNil(NvSniffedMedia.sniff([0xFF, 0xEA], declared: "audio/mpeg"))
        XCTAssertNil(NvSniffedMedia.sniff([0xFF, 0xF8], declared: "audio/mpeg"))
        XCTAssertEqual(NvSniffedMedia.sniff([0xFF, 0xFB], declared: "audio/mpeg")?.fileExtension, "mp3")
    }

    func testFileBackedStoreSharesStateAcrossInstances() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("nv-group-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        // Two instances stand in for the app and the extension process.
        let app = NvNotificationAppGroupStore(directory: dir)
        let ext = NvNotificationAppGroupStore(directory: dir)
        DispatchQueue.concurrentPerform(iterations: 100) { i in
            (i.isMultiple(of: 2) ? app : ext).incrementUnread()
        }
        XCTAssertEqual(app.unreadCount, 100)
        ext.appendReceipt(NvNotificationReceipt(id: "r1", title: "T", receivedUnixMs: 1))
        XCTAssertEqual(app.drainReceipts().map(\.id), ["r1"])
        XCTAssertTrue(ext.receipts().isEmpty)
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent("nv-notifications-store.plist").path))
        // A torn / foreign file is treated as empty state, never a crash.
        try Data("garbage".utf8).write(to: dir.appendingPathComponent("nv-notifications-store.plist"))
        XCTAssertEqual(ext.unreadCount, 0)
        XCTAssertEqual(ext.incrementUnread(by: Int.max), Int.max)
        XCTAssertEqual(ext.incrementUnread(), Int.max)
    }
}
