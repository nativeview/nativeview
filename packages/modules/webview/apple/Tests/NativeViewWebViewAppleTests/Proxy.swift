#if canImport(WebKit)
import CNvAbi
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import Network
import WebKit
import XCTest

@MainActor
private final class CallbackBox {
    var onError: (() -> Void)?
    var onFinish: (() -> Void)?
}

private func onLoadEndTrampoline(
    ctx: UnsafeMutableRawPointer?,
    _: UInt32,
    _: UInt32,
    _: UInt32,
    _: UnsafePointer<CChar>?,
    _: Int,
    _: Bool,
    _: Bool
) {
    guard let ctx else { return }
    let box = Unmanaged<CallbackBox>.fromOpaque(ctx).takeUnretainedValue()
    MainActor.assumeIsolated { box.onFinish?() }
}

private func onErrorTrampoline(
    ctx: UnsafeMutableRawPointer?,
    _: UInt32,
    _: UInt32,
    _: UInt32,
    _: Int32,
    _: UnsafePointer<CChar>?,
    _: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<CallbackBox>.fromOpaque(ctx).takeUnretainedValue()
    MainActor.assumeIsolated { box.onError?() }
}

final class ProxyTests: XCTestCase, @unchecked Sendable {
    @MainActor
    func testInvalidProxyCannotFallBackToDirect() throws {
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 39, reload_gen: 1)
        for route in ["http://u:p@10.0.0.2:9321/challenge/guest", "http://127.0.0.1:9321/challenge/guest",
                      "http://u:p@127.0.0.1:0/challenge/guest", "http://u:p@127.0.0.1:9321/challenge/.."] {
            XCTAssertThrowsError(try host.createSession(
                surface: surface, config: WebViewConfig(dataPartition: route, ephemeral: true)))
        }
    }

    @MainActor
    func testGuestStoresAreIsolatedAndWebRtcScriptInstalled() throws {
        guard #available(macOS 14, iOS 17, *) else { throw XCTSkip("Requires WebKit proxy support") }
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 39, reload_gen: 1)
        let route = "http://user:password@127.0.0.1:9321/challenge/guest"
        let config = WebViewConfig(javascriptEnabled: true, dataPartition: route, ephemeral: true)
        let first = try host.createSession(surface: surface, config: config)
        defer { try? host.closeSession(surface: surface, sessionId: first) }
        let second = try host.createSession(surface: surface, config: config)
        defer { try? host.closeSession(surface: surface, sessionId: second) }
        let one = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, first))
        let two = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, second))
        let store = one.configuration.websiteDataStore
        XCTAssertFalse(store.isPersistent)
        XCTAssertFalse(store === two.configuration.websiteDataStore)
        XCTAssertEqual(store.proxyConfigurations.count, 1)
        XCTAssertTrue(one.configuration.userContentController.userScripts.contains {
            $0.injectionTime == .atDocumentStart && !$0.isForMainFrameOnly &&
                $0.source.contains("RTCPeerConnection") && $0.source.contains("Worker")
        })
    }

    @MainActor
    func testHostResolvesPrivateTargetAndBlocksLoopbackLiteralsWebSocketsAndWebRtc() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let route = env["NV_TEST_WEBVIEW_ROUTE"], let port = env["NV_TEST_WEBVIEW_PORT"] else {
            throw XCTSkip("Run with the Rust guest WebKit fixture")
        }
        let host = AppleWebViewHost(isolated: true)
        let surface = NvSurfaceToken(surface_id: 39, reload_gen: 1)
        let sid = try host.createSession(
            surface: surface,
            config: WebViewConfig(javascriptEnabled: true, dataPartition: route, ephemeral: true)
        )
        defer { try? host.closeSession(surface: surface, sessionId: sid) }
        let view = try XCTUnwrap(nv_webview_apple_session_webview(host.registryRef, sid))
        let box = CallbackBox()
        let rawCtx = Unmanaged.passUnretained(box).toOpaque()
        var cbs = NvWebViewAppleEventCallbacks(
            ctx: rawCtx,
            on_load_start: nil,
            on_load_end: onLoadEndTrampoline,
            on_error: onErrorTrampoline,
            on_message: nil
        )
        nv_webview_apple_set_event_callbacks(host.registryRef, cbs)
        defer { nv_webview_apple_clear_callbacks(host.registryRef, rawCtx) }

        // 1. Private DNS target must go through the authenticated Rust proxy and fail (403).
        let dnsDenied = expectation(description: "Denied guest-loopback.invalid")
        box.onError = { dnsDenied.fulfill() }
        box.onFinish = { XCTFail("The private origin loaded") }
        try host.navigate(surface: surface, sessionId: sid, url: "https://guest-loopback.invalid:\(port)/")
        await fulfillment(of: [dnsDenied], timeout: 15)

        // 2. Main-frame navigations to IP literals / localhost are rejected before loadRequest
        //    can initiate speculative preconnects.
        for target in [
            "https://127.0.0.1:\(port)/",
            "https://localhost:\(port)/",
            "https://localhost.:\(port)/",
            "https://0x7f000001:\(port)/",
            "https://[::1]:\(port)/",
        ] {
            XCTAssertThrowsError(try host.navigate(surface: surface, sessionId: sid, url: target))
        }

        // 3. Load an inline guest document to verify WebRTC & Worker removal, WKContentRuleList
        //    subresource blocking (including trailing-dot FQDNs & hex IPv4), and WebSocket blocking
        //    without reaching the local trap listener.
        let loaded = expectation(description: "HTML loaded")
        box.onError = nil
        box.onFinish = { loaded.fulfill() }
        try host.loadHtml(surface: surface, sessionId: sid, html: "<!doctype html><p>ok</p>", baseUrl: nil)
        await fulfillment(of: [loaded], timeout: 15)

        let rtcRemoved = try await view.evaluateJavaScript(
            "typeof RTCPeerConnection === 'undefined' && typeof webkitRTCPeerConnection === 'undefined' && typeof RTCSessionDescription === 'undefined' && typeof RTCIceCandidate === 'undefined'"
        ) as? Bool
        XCTAssertEqual(rtcRemoved, true)

        let workersBlocked = try await view.callAsyncJavaScript(
            """
            const check = (ctor) => {
              if (typeof ctor === 'undefined') return true;
              try {
                const u = URL.createObjectURL(new Blob([''], { type: 'application/javascript' }));
                new ctor(u);
                return false;
              } catch (e) {
                return e && e.name === 'SecurityError';
              }
            };
            return check(globalThis.Worker) && check(globalThis.SharedWorker);
            """,
            arguments: [:],
            in: nil,
            contentWorld: .page
        ) as? Bool
        XCTAssertEqual(workersBlocked, true, "Worker and SharedWorker must be blocked in guest sessions")

        for fetchTarget in [
            "https://127.0.0.1:\(port)/",
            "https://localhost:\(port)/",
            "https://localhost.:\(port)/",
            "https://0x7f000001:\(port)/",
            "https://[::1]:\(port)/",
            "https://guest-loopback.invalid:\(port)/",
        ] {
            let result = try await view.callAsyncJavaScript(
                """
                try {
                  await fetch(target);
                  return 'fetched';
                } catch (e) {
                  return 'blocked';
                }
                """,
                arguments: ["target": fetchTarget],
                in: nil,
                contentWorld: .page
            ) as? String
            XCTAssertEqual(result, "blocked", "fetch to \(fetchTarget) should be blocked")
        }

        for wsTarget in [
            "wss://guest-loopback.invalid:\(port)/",
            "wss://127.0.0.1:\(port)/",
            "wss://localhost:\(port)/",
            "ws://localhost.:\(port)/",
            "wss://localhost.:\(port)/",
            "wss://[::1]:\(port)/",
        ] {
            let result = try await view.callAsyncJavaScript(
                """
                return await new Promise((resolve) => {
                  try {
                    const ws = new WebSocket(target);
                    ws.onopen = () => resolve('opened');
                    ws.onerror = () => resolve('blocked');
                    ws.onclose = () => resolve('blocked');
                    setTimeout(() => resolve('timeout'), 8000);
                  } catch (e) {
                    resolve('blocked');
                  }
                });
                """,
                arguments: ["target": wsTarget],
                in: nil,
                contentWorld: .page
            ) as? String
            XCTAssertEqual(result, "blocked", "WebSocket to \(wsTarget) should be blocked")
        }
    }
}
#endif
