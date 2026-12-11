import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import XCTest

#if os(macOS)
import AppKit
import WebKit

/// Minimal localhost HTTP/1.1 test server on `127.0.0.1:<ephemeral_port>` so live `WKWebView`
/// sessions run on a real HTTP origin where `document.cookie` and `localStorage` are permitted.
private final class LoopbackHtmlServer: @unchecked Sendable {
    private let listenFd: Int32
    let port: UInt16
    private let queue = DispatchQueue(label: "nv.webview.isolation.http")
    private var closed = false

    init() throws {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        var yes: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bindRc = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bindRc == 0 else {
            Darwin.close(fd)
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        guard Darwin.listen(fd, 16) == 0 else {
            Darwin.close(fd)
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }

        var bound = sockaddr_in()
        var boundLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &bound) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.getsockname(fd, $0, &boundLen)
            }
        }
        self.listenFd = fd
        self.port = UInt16(bigEndian: bound.sin_port)

        queue.async { [weak self] in
            self?.acceptLoop()
        }
    }

    var originUrl: String { "http://127.0.0.1:\(port)/" }

    private func acceptLoop() {
        let body = "<!doctype html><html><body>nv-isolation-test</body></html>"
        let response =
            "HTTP/1.1 200 OK\r\n" +
            "Content-Type: text/html; charset=utf-8\r\n" +
            "Content-Length: \(body.utf8.count)\r\n" +
            "Connection: close\r\n\r\n" +
            body
        let respBytes = Array(response.utf8)
        while !closed {
            var clientAddr = sockaddr_in()
            var clientLen = socklen_t(MemoryLayout<sockaddr_in>.size)
            let clientFd = withUnsafeMutablePointer(to: &clientAddr) { ptr in
                ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    Darwin.accept(listenFd, $0, &clientLen)
                }
            }
            if clientFd < 0 { break }
            var reqBuf = [UInt8](repeating: 0, count: 1024)
            _ = Darwin.recv(clientFd, &reqBuf, reqBuf.count, 0)
            respBytes.withUnsafeBytes { raw in
                if let base = raw.baseAddress {
                    _ = Darwin.send(clientFd, base, raw.count, 0)
                }
            }
            Darwin.close(clientFd)
        }
    }

    func stop() {
        closed = true
        Darwin.shutdown(listenFd, SHUT_RDWR)
        Darwin.close(listenFd)
    }

    deinit {
        if !closed { stop() }
    }
}

final class WebViewStorageIsolationTests: XCTestCase {
    @MainActor
    private func spinUntil(timeout: TimeInterval = 5.0, predicate: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if predicate() { return true }
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        }
        return predicate()
    }

    @MainActor
    private func evalSync(
        _ host: AppleWebViewHost,
        surface: NvSurfaceToken,
        sessionId: UInt32,
        reqId: UInt64,
        script: String
    ) throws -> String {
        let outcome = NvLockedState<Result<String, DirectError>?>(nil)
        host.evaluateScript(surface: surface, requestId: reqId, sessionId: sessionId, script: script) { res in
            outcome.withLock { $0 = res }
        }
        XCTAssertTrue(spinUntil(timeout: 5.0) { outcome.withLock { $0 != nil } }, "evaluateScript timed out: \(script)")
        return try XCTUnwrap(outcome.withLock { $0 }).get()
    }

    @MainActor
    private func waitForOriginReady(
        _ host: AppleWebViewHost,
        surface: NvSurfaceToken,
        sessionId: UInt32,
        expectedPort: UInt16,
        reqBase: UInt64
    ) {
        var nextReq = reqBase
        let ready = spinUntil(timeout: 8.0) {
            let got = NvLockedState<String?>(nil)
            let req = nextReq
            nextReq += 1
            host.evaluateScript(
                surface: surface,
                requestId: req,
                sessionId: sessionId,
                script: "document.readyState + '|' + location.port"
            ) { res in
                got.withLock { $0 = try? res.get() }
            }
            _ = self.spinUntil(timeout: 0.5) { got.withLock { $0 != nil } }
            return got.withLock { $0 } == "complete|\(expectedPort)"
        }
        XCTAssertTrue(ready, "WKWebView session \(sessionId) did not finish loading http://127.0.0.1:\(expectedPort)/")
    }

    @MainActor
    func testDataPartitionValidationRejectsInvalidIdentifiers() {
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 210, reload_gen: 1)

        for bad in ["", ".", "..", "a..b", "a/b", "a\\b", "bad id", String(repeating: "x", count: 129)] {
            XCTAssertThrowsError(
                try host.createSession(
                    surface: surface,
                    config: WebViewConfig(
                        initialUrl: "about:blank",
                        allowsBackForward: true,
                        javascriptEnabled: true,
                        userAgent: nil,
                        dataPartition: bad,
                        ephemeral: false
                    )
                ),
                "invalid partition \(bad.debugDescription) must throw"
            ) { err in
                XCTAssertEqual(err as? DirectError, DirectError.status(Int32(NV_WEBVIEW_APPLE_INVALID_ARG)))
            }
        }
        XCTAssertEqual(nv_webview_apple_session_count(host.registryRef), 0)
    }

    @MainActor
    func testLiveWKWebViewIsolatesCookiesAndLocalStorageAcrossPartitionsAndEphemeralSessions() throws {
        let _ = NSApplication.shared
        let server = try LoopbackHtmlServer()
        defer { server.stop() }

        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 211, reload_gen: 1)
        let runTag = UUID().uuidString.prefix(8)
        let partA = "nv-iso-a-\(runTag)"
        let partB = "nv-iso-b-\(runTag)"

        let sidA = try host.createSession(
            surface: surface,
            config: WebViewConfig(
                initialUrl: server.originUrl,
                allowsBackForward: true,
                javascriptEnabled: true,
                userAgent: nil,
                dataPartition: partA,
                ephemeral: false
            )
        )
        let sidB = try host.createSession(
            surface: surface,
            config: WebViewConfig(
                initialUrl: server.originUrl,
                allowsBackForward: true,
                javascriptEnabled: true,
                userAgent: nil,
                dataPartition: partB,
                ephemeral: false
            )
        )
        let sidEph1 = try host.createSession(
            surface: surface,
            config: WebViewConfig(
                initialUrl: server.originUrl,
                allowsBackForward: true,
                javascriptEnabled: true,
                userAgent: nil,
                dataPartition: nil,
                ephemeral: true
            )
        )
        let sidEph2 = try host.createSession(
            surface: surface,
            config: WebViewConfig(
                initialUrl: server.originUrl,
                allowsBackForward: true,
                javascriptEnabled: true,
                userAgent: nil,
                dataPartition: partA,
                ephemeral: true
            )
        )

        let wvA = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, sidA))
        let wvB = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, sidB))
        let wvEph1 = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, sidEph1))
        let wvEph2 = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, sidEph2))
        XCTAssertFalse(wvEph1.configuration.websiteDataStore.isPersistent, "ephemeral session 1 must be nonPersistent")
        XCTAssertFalse(wvEph2.configuration.websiteDataStore.isPersistent, "ephemeral=true overrides dataPartition")

        var idsToRemove: [UUID] = []
        if #available(macOS 14.0, *) {
            XCTAssertTrue(wvA.configuration.websiteDataStore.isPersistent)
            XCTAssertTrue(wvB.configuration.websiteDataStore.isPersistent)
            let idA = try XCTUnwrap(wvA.configuration.websiteDataStore.identifier)
            let idB = try XCTUnwrap(wvB.configuration.websiteDataStore.identifier)
            XCTAssertNotEqual(idA, idB, "distinct partitions must produce distinct WKWebsiteDataStore UUIDs")
            XCTAssertEqual(idA.uuid.6 & 0xF0, 0x80, "partition UUID must use RFC 9562 v8 version nibble")
            XCTAssertEqual(idA.uuid.8 & 0xC0, 0x80, "partition UUID must use RFC 9562 variant 1 bits")
            idsToRemove = [idA, idB]
        }

        defer {
            host.onSurfaceTeardown(surface: surface)
            if #available(macOS 14.0, *) {
                for id in idsToRemove {
                    let done = expectation(description: "remove store \(id)")
                    WKWebsiteDataStore.remove(forIdentifier: id) { _ in done.fulfill() }
                    wait(for: [done], timeout: 5.0)
                }
            }
        }

        waitForOriginReady(host, surface: surface, sessionId: sidA, expectedPort: server.port, reqBase: 100)
        waitForOriginReady(host, surface: surface, sessionId: sidB, expectedPort: server.port, reqBase: 200)
        waitForOriginReady(host, surface: surface, sessionId: sidEph1, expectedPort: server.port, reqBase: 300)
        waitForOriginReady(host, surface: surface, sessionId: sidEph2, expectedPort: server.port, reqBase: 400)

        // Write cookie + localStorage in partition A.
        _ = try evalSync(
            host,
            surface: surface,
            sessionId: sidA,
            reqId: 1001,
            script: "document.cookie = 'nv_iso=from_a; path=/'; localStorage.setItem('nv_k', 'from_a'); 'ok'"
        )
        let aCookie = try evalSync(host, surface: surface, sessionId: sidA, reqId: 1002, script: "document.cookie")
        let aStorage = try evalSync(host, surface: surface, sessionId: sidA, reqId: 1003, script: "localStorage.getItem('nv_k')")
        XCTAssertTrue(aCookie.contains("nv_iso=from_a"), "partition A must see its own cookie, got \(aCookie)")
        XCTAssertEqual(aStorage, "from_a")

        // Partition B and both ephemeral sessions MUST NOT see partition A's cookie or localStorage.
        let bCookie = try evalSync(host, surface: surface, sessionId: sidB, reqId: 1004, script: "document.cookie")
        let bStorage = try evalSync(host, surface: surface, sessionId: sidB, reqId: 1005, script: "String(localStorage.getItem('nv_k'))")
        XCTAssertFalse(bCookie.contains("from_a"), "partition B leaked cookie from partition A: \(bCookie)")
        XCTAssertEqual(bStorage, "null", "partition B leaked localStorage from partition A: \(bStorage)")

        let eph1Cookie = try evalSync(host, surface: surface, sessionId: sidEph1, reqId: 1006, script: "document.cookie")
        let eph1Storage = try evalSync(host, surface: surface, sessionId: sidEph1, reqId: 1007, script: "String(localStorage.getItem('nv_k'))")
        XCTAssertFalse(eph1Cookie.contains("from_a"), "ephemeral 1 leaked cookie from partition A: \(eph1Cookie)")
        XCTAssertEqual(eph1Storage, "null", "ephemeral 1 leaked localStorage from partition A: \(eph1Storage)")

        // Write cookie + localStorage in ephemeral 1; ephemeral 2 MUST NOT see it.
        _ = try evalSync(
            host,
            surface: surface,
            sessionId: sidEph1,
            reqId: 1008,
            script: "document.cookie = 'nv_iso=from_eph1; path=/'; localStorage.setItem('nv_k', 'from_eph1'); 'ok'"
        )
        let eph2Cookie = try evalSync(host, surface: surface, sessionId: sidEph2, reqId: 1009, script: "document.cookie")
        let eph2Storage = try evalSync(host, surface: surface, sessionId: sidEph2, reqId: 1010, script: "String(localStorage.getItem('nv_k'))")
        XCTAssertFalse(eph2Cookie.contains("from_eph1"), "ephemeral 2 leaked cookie from ephemeral 1: \(eph2Cookie)")
        XCTAssertFalse(eph2Cookie.contains("from_a"), "ephemeral 2 leaked cookie from partition A: \(eph2Cookie)")
        XCTAssertEqual(eph2Storage, "null", "ephemeral 2 leaked localStorage: \(eph2Storage)")

        // On macOS 14+, opening another session with the SAME `dataPartition` (`partA`) shares storage.
        if #available(macOS 14.0, *) {
            let sidA2 = try host.createSession(
                surface: surface,
                config: WebViewConfig(
                    initialUrl: server.originUrl,
                    allowsBackForward: true,
                    javascriptEnabled: true,
                    userAgent: nil,
                    dataPartition: partA,
                    ephemeral: false
                )
            )
            waitForOriginReady(host, surface: surface, sessionId: sidA2, expectedPort: server.port, reqBase: 500)
            let a2Cookie = try evalSync(host, surface: surface, sessionId: sidA2, reqId: 1011, script: "document.cookie")
            let a2Storage = try evalSync(host, surface: surface, sessionId: sidA2, reqId: 1012, script: "localStorage.getItem('nv_k')")
            XCTAssertTrue(a2Cookie.contains("nv_iso=from_a"), "same partition A2 must share cookie, got \(a2Cookie)")
            XCTAssertEqual(a2Storage, "from_a", "same partition A2 must share localStorage")
        }
    }
}
#endif
