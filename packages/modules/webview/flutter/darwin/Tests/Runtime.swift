import AppKit
import FlutterMacOS
import Foundation
import WebKit

private var failureCount = 0

private func expect(_ condition: @autoclosure () -> Bool, _ message: String, file: StaticString = #file, line: UInt = #line) {
    if !condition() {
        fputs("FAIL [\(file):\(line)] \(message)\n", stderr)
        failureCount += 1
    }
}

private func spinMainRunLoop(seconds: TimeInterval = 0.05) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

private func spinUntil(timeout: TimeInterval = 5.0, predicate: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if predicate() { return true }
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    }
    return predicate()
}

private final class RecordingMessenger: NSObject, FlutterBinaryMessenger {
    struct CallRecord {
        let method: String
        let arguments: Any?
    }

    var outgoing: [CallRecord] = []
    var replyHandler: ((FlutterMethodCall) -> Any?)?

    func send(onChannel channel: String, message: Data?) {
        send(onChannel: channel, message: message, binaryReply: nil)
    }

    func send(onChannel channel: String, message: Data?, binaryReply callback: FlutterBinaryReply?) {
        guard let message else {
            callback?(nil)
            return
        }
        let codec = FlutterStandardMethodCodec.sharedInstance()
        let call = codec.decodeMethodCall(message)
        outgoing.append(CallRecord(method: call.method, arguments: call.arguments))
        if let handler = replyHandler {
            let reply = handler(call)
            if let err = reply as? FlutterError {
                callback?(codec.encodeErrorEnvelope(err))
            } else if (reply as AnyObject?) === FlutterMethodNotImplemented {
                callback?(nil)
            } else {
                callback?(codec.encodeSuccessEnvelope(reply))
            }
        } else if call.method == "shouldAllowNavigation" {
            callback?(codec.encodeSuccessEnvelope(true))
        } else {
            callback?(codec.encodeSuccessEnvelope(nil))
        }
    }

    func setMessageHandlerOnChannel(_ channel: String, binaryMessageHandler handler: FlutterBinaryMessageHandler?) -> FlutterBinaryMessengerConnection {
        return 1
    }

    func cleanUpConnection(_ connection: FlutterBinaryMessengerConnection) {}
}

private func invokeSync(_ plugin: NvWebViewFlutterPlugin, _ method: String, _ args: [String: Any]? = nil) -> Any? {
    var output: Any?
    var done = false
    plugin.handle(FlutterMethodCall(methodName: method, arguments: args)) { res in
        output = res
        done = true
    }
    _ = spinUntil(timeout: 2.0) { done }
    return output
}

private func testPolicyParity() {
    // URL byte limit (8 KiB) before trimming.
    let exactLimit = "https://a.co/" + String(repeating: "x", count: NvWebviewPolicy.webviewMaxUrlBytes - 13)
    expect(exactLimit.utf8.count == NvWebviewPolicy.webviewMaxUrlBytes, "exact URL limit length")
    expect(NvWebViewFlutterPlugin.validateNavigationUrl(exactLimit) != nil, "exact 8 KiB URL allowed")
    expect(NvWebViewFlutterPlugin.validateNavigationUrl(exactLimit + "x") == nil, "oversized > 8 KiB URL rejected")
    expect(NvWebViewFlutterPlugin.validateNavigationUrl(" " + exactLimit) == nil, "leading space pushing over 8 KiB rejected")

    // Canonical scheme + authority rules.
    expect(NvWebViewFlutterPlugin.validateNavigationUrl("  HTTPS://Example.COM/p?q=1") == "HTTPS://Example.COM/p?q=1", "leading space trimmed")
    expect(NvWebViewFlutterPlugin.validateNavigationUrl("http://localhost:8080/a") == "http://localhost:8080/a", "http allowed")
    expect(NvWebViewFlutterPlugin.validateNavigationUrl("ABOUT:BLANK") == "ABOUT:BLANK", "about:blank allowed")
    for bad in [
        "", "   ", "javascript:alert(1)", "data:text/html,hi", "file:///etc/passwd",
        "//evil.com/x", "https://", "https:///no-host", "https://bad host/a",
        "\thttps://example.com", "https://example.com/\n", "https://example.com/\u{7f}",
    ] {
        expect(NvWebViewFlutterPlugin.validateNavigationUrl(bad) == nil, "must reject URL: \(bad.debugDescription)")
    }

    // Clamp message body on valid UTF-8 boundary (4-byte emoji).
    let emoji = "😀"
    expect(emoji.utf8.count == 4, "emoji is 4 UTF-8 bytes")
    let clamped = NvWebViewFlutterPlugin.clampMessageBody(String(repeating: emoji, count: 10), maxBytes: 10)
    expect(clamped.utf8.count == 8 && clamped == "😀😀", "clampMessageBody must not split multi-byte UTF-8")

    // data_partition policy parity.
    expect(NvWebviewPolicy.webviewMaxDataPartitionBytes == 128, "data partition max length is 128")
    expect(NvWebViewFlutterPlugin.validateDataPartition("tenant_a-1.0") == "tenant_a-1.0", "valid partition accepted")
    expect(NvWebViewFlutterPlugin.validateDataPartition(String(repeating: "a", count: 128)) != nil, "128-char partition accepted")
    expect(NvWebViewFlutterPlugin.validateDataPartition(String(repeating: "a", count: 129)) == nil, "129-char partition rejected")
    for badPart in ["", ".", "..", "a..b", "a/b", "a\\b", "bad id", "é"] {
        expect(NvWebViewFlutterPlugin.validateDataPartition(badPart) == nil, "must reject partition: \(badPart.debugDescription)")
    }
}

private func testContainerWeakLifetimeWindowDetachAndRemountRace() {
    let messenger = RecordingMessenger()
    let channel = FlutterMethodChannel(name: NvWebViewFlutterPlugin.channelName, binaryMessenger: messenger)
    let plugin = NvWebViewFlutterPlugin(channel: channel)
    let factory = WebViewPlatformViewFactory(plugin: plugin)

    _ = invokeSync(plugin, "createSession", ["sessionId": 1, "initialUrl": ""])
    expect(plugin.sessionCount == 1, "session created")

    // 1. Weak container map must NOT retain container after caller drops it.
    weak var weakContainer1: WebViewContainerView?
    autoreleasepool {
        let view1 = factory.create(withViewIdentifier: 10, arguments: ["sessionId": 1, "scrollable": false]) as! WebViewContainerView
        weakContainer1 = view1
        spinMainRunLoop()
        expect(plugin.sessionWebView(for: 1)?.superview === view1, "WKWebView mounted in container 1")
        if let controlled = plugin.sessionWebView(for: 1) as? ScrollControlledWebView {
            expect(controlled.scrollingEnabled == false, "initial creationParams scrollable=false applied on macOS")
        }
    }
    spinMainRunLoop()
    expect(weakContainer1 == nil, "WebViewContainerView must deallocate without strong retain cycle in plugin.containers")
    expect(plugin.trackedContainerCount == 0, "nil container box pruned")

    // 2. Identity check: unregistering an older container MUST NOT evict a newer container.
    let oldContainer = factory.create(withViewIdentifier: 11, arguments: ["sessionId": 1, "scrollable": true]) as! WebViewContainerView
    let newContainer = factory.create(withViewIdentifier: 12, arguments: ["sessionId": 1, "scrollable": true]) as! WebViewContainerView
    spinMainRunLoop()
    plugin.unregisterContainer(oldContainer, sessionId: 1)
    expect(plugin.sessionWebView(for: 1)?.superview === newContainer, "unregistering old container must not evict newer container")

    // 3. Window removal triggers viewWillMove(toWindow: nil) and detaches cleanly without destroying session.
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 300, height: 200),
        styleMask: [.titled],
        backing: .buffered,
        defer: false
    )
    window.contentView?.addSubview(newContainer)
    spinMainRunLoop()
    expect(newContainer.window === window, "container added to window")
    newContainer.removeFromSuperview()
    spinMainRunLoop()
    expect(plugin.sessionWebView(for: 1)?.superview == nil, "viewWillMove(toWindow: nil) detached WKWebView")
    expect(plugin.sessionCount == 1, "detaching container preserves session")

    // 4. viewId remount race & explicit setScrollable preservation.
    _ = invokeSync(plugin, "setScrollable", ["sessionId": 1, "scrollable": false])
    let c3 = factory.create(withViewIdentifier: 13, arguments: ["sessionId": 1, "scrollable": true]) as! WebViewContainerView
    spinMainRunLoop()
    if let controlled = plugin.sessionWebView(for: 1) as? ScrollControlledWebView {
        expect(controlled.scrollingEnabled == false, "explicit setScrollable must not be clobbered by container creationParams")
    }
    _ = invokeSync(plugin, "attachView", ["sessionId": 1, "viewId": 100, "scrollable": true])
    _ = invokeSync(plugin, "attachView", ["sessionId": 1, "viewId": 200, "scrollable": false])
    _ = invokeSync(plugin, "detachView", ["sessionId": 1, "viewId": 100])
    expect(plugin.sessionWebView(for: 1)?.superview === c3, "stale detachView(100) must NOT detach active viewId 200")
    _ = invokeSync(plugin, "detachView", ["sessionId": 1, "viewId": 200])
    expect(plugin.sessionWebView(for: 1)?.superview == nil, "matching detachView(200) detaches WKWebView")

    plugin.detach()
    spinMainRunLoop()
}

private func testLiveWKWebViewPolicyCallbacksAndDeinit() {
    let messenger = RecordingMessenger()
    let channel = FlutterMethodChannel(name: NvWebViewFlutterPlugin.channelName, binaryMessenger: messenger)
    let plugin = NvWebViewFlutterPlugin(channel: channel)

    _ = invokeSync(plugin, "createSession", ["sessionId": 2, "initialUrl": "", "javascriptEnabled": true])

    // Oversized postMessage rejected with NV_-4.
    let huge = String(repeating: "m", count: NvWebviewPolicy.webviewMaxMessageBytes + 1)
    let err = invokeSync(plugin, "postMessage", ["sessionId": 2, "message": huge]) as? FlutterError
    expect(err?.code == "NV_-4", "oversized postMessage must return NV_-4, got \(String(describing: err?.code))")

    // Inbound script message clamped at 256 KiB UTF-8.
    messenger.outgoing.removeAll()
    plugin.session(for: 2)?.handleScriptMessageBody(huge)
    spinMainRunLoop()
    let scriptMsg = messenger.outgoing.first { $0.method == "onScriptMessage" }
    let body = (scriptMsg?.arguments as? [String: Any])?["body"] as? String
    expect(body?.utf8.count == NvWebviewPolicy.webviewMaxMessageBytes, "inbound script message clamped to 256 KiB")

    // shouldAllowNavigation fail-closed on FlutterError, allow on true & FlutterMethodNotImplemented, cancel on false.
    let session = plugin.session(for: 2)!
    func checkDecision(reply: Any?) -> WKNavigationActionPolicy? {
        messenger.replyHandler = { _ in reply }
        var decision: WKNavigationActionPolicy?
        session.decidePolicy(forUrl: "https://example.com/test") { decision = $0 }
        _ = spinUntil(timeout: 2.0) { decision != nil }
        return decision
    }
    expect(checkDecision(reply: true) == .allow, "explicit true allows navigation")
    expect(checkDecision(reply: false) == .cancel, "explicit false cancels navigation")
    expect(checkDecision(reply: FlutterError(code: "ERR", message: "boom", details: nil)) == .cancel, "FlutterError fails closed (.cancel)")
    expect(checkDecision(reply: FlutterMethodNotImplemented) == .allow, "FlutterMethodNotImplemented falls back to allow for safe URL")
    messenger.replyHandler = nil

    // Live WKWebView HTML load & evaluateScript.
    _ = invokeSync(plugin, "loadHtml", ["sessionId": 2, "html": "<html><body><script>window.__nv=41;</script></body></html>"])
    _ = spinUntil(timeout: 5.0) { messenger.outgoing.contains { $0.method == "onNavigationFinished" } }
    let evalResult = invokeSync(plugin, "evaluateScript", ["sessionId": 2, "script": "window.__nv + 1", "requestId": 7]) as? String
    expect(evalResult == "42", "live WKWebView evaluateScript returned 42, got \(String(describing: evalResult))")

    // requestId == 0 cancellation on destroySession.
    var zeroRes: Any?
    plugin.handle(FlutterMethodCall(methodName: "evaluateScript", arguments: ["sessionId": 2, "script": "1+1", "requestId": 0])) {
        zeroRes = $0
    }
    _ = invokeSync(plugin, "destroySession", ["sessionId": 2])
    let zeroErr = zeroRes as? FlutterError
    expect(zeroErr?.code == "NV_-6", "requestId == 0 eval cancelled with NV_-6 on destroySession, got \(String(describing: zeroRes))")

    // Detached error code parity: NV_-10.
    plugin.detach()
    spinMainRunLoop()
    let detachedErr = invokeSync(plugin, "capabilities") as? FlutterError
    expect(detachedErr?.code == "NV_-10", "detached plugin must return NV_-10, got \(String(describing: detachedErr?.code))")

    // Background-thread Plugin.deinit must dispatch teardown to main thread and release WebViewSession cleanly.
    weak var weakSession: WebViewSession?
    var bgPendingResult: Any?
    let bgDone = DispatchSemaphore(value: 0)
    do {
        var bgPlugin: NvWebViewFlutterPlugin? = NvWebViewFlutterPlugin(channel: nil)
        _ = invokeSync(bgPlugin!, "createSession", ["sessionId": 99, "initialUrl": ""])
        weakSession = bgPlugin!.session(for: 99)
        bgPlugin!.handle(FlutterMethodCall(methodName: "evaluateScript", arguments: ["sessionId": 99, "script": "1+1", "requestId": 0])) {
            bgPendingResult = $0
        }
        let moved = bgPlugin
        bgPlugin = nil
        DispatchQueue.global(qos: .userInitiated).async {
            _ = moved
            bgDone.signal()
        }
    }
    _ = bgDone.wait(timeout: .now() + 2.0)
    let cleaned = spinUntil(timeout: 3.0) { weakSession == nil && (bgPendingResult as? FlutterError)?.code == "NV_-6" }
    expect(cleaned, "background-thread Plugin.deinit must cancel pending eval (NV_-6) and deallocate WebViewSession")
}

private func testPartitionAndEphemeralDataStoreSelection() {
    let messenger = RecordingMessenger()
    let channel = FlutterMethodChannel(name: NvWebViewFlutterPlugin.channelName, binaryMessenger: messenger)
    let plugin = NvWebViewFlutterPlugin(channel: channel)

    // Invalid dataPartition rejected with NV_-4.
    let badErr = invokeSync(plugin, "createSession", ["sessionId": 30, "initialUrl": "", "dataPartition": "../escape"]) as? FlutterError
    expect(badErr?.code == "NV_-4", "invalid dataPartition must return NV_-4, got \(String(describing: badErr?.code))")
    expect(plugin.sessionCount == 0, "invalid dataPartition must not allocate session")

    // Ephemeral session uses non-persistent WKWebsiteDataStore.
    _ = invokeSync(plugin, "createSession", ["sessionId": 31, "initialUrl": "", "ephemeral": true])
    let ephStore = plugin.sessionWebView(for: 31)?.configuration.websiteDataStore
    expect(ephStore != nil && !ephStore!.isPersistent, "ephemeral session must use nonPersistent WKWebsiteDataStore")

    // Distinct dataPartitions get distinct WKWebsiteDataStore instances on macOS 14+.
    _ = invokeSync(plugin, "createSession", ["sessionId": 32, "initialUrl": "", "dataPartition": "flutter-part-a"])
    _ = invokeSync(plugin, "createSession", ["sessionId": 33, "initialUrl": "", "dataPartition": "flutter-part-b"])
    let storeA = plugin.sessionWebView(for: 32)?.configuration.websiteDataStore
    let storeB = plugin.sessionWebView(for: 33)?.configuration.websiteDataStore
    if #available(macOS 14.0, *) {
        expect(storeA != nil && storeB != nil && storeA !== storeB, "distinct partitions must use distinct WKWebsiteDataStore instances")
        expect(storeA!.isPersistent && storeB!.isPersistent, "named partitions on macOS 14+ must be persistent")
        expect(storeA!.identifier != nil && storeB!.identifier != nil && storeA!.identifier != storeB!.identifier, "partition store UUIDs must differ")
        if let idA = storeA!.identifier {
            expect((idA.uuid.6 & 0xF0) == 0x80, "partition UUID must use RFC 9562 v8 version nibble")
            expect((idA.uuid.8 & 0xC0) == 0x80, "partition UUID must use RFC 9562 variant 1 bits")
        }
    } else {
        expect(storeA != nil && !storeA!.isPersistent, "pre-macOS 14 fallback must be nonPersistent")
    }

    plugin.detach()
    spinMainRunLoop()
}

@main
struct WebViewDarwinRuntimeTests {
    static func main() {
        _ = NSApplication.shared
        testPolicyParity()
        testContainerWeakLifetimeWindowDetachAndRemountRace()
        testLiveWKWebViewPolicyCallbacksAndDeinit()
        testPartitionAndEphemeralDataStoreSelection()
        if failureCount > 0 {
            fputs("WebViewDarwinRuntimeTests: \(failureCount) failure(s)\n", stderr)
            exit(1)
        }
        print("WebViewDarwinRuntimeTests: ALL PASSED")
    }
}
