import AppKit
import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import NativeViewWebViewSwiftUI
import ShowcaseKit
import WebKit
import XCTest

@MainActor
private func pumpRunLoopUntil(timeout: TimeInterval = 5.0, condition: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while !condition() && Date() < deadline {
        RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
    }
    return condition()
}

final class WebViewShowcaseTests: XCTestCase {
    @MainActor
    func testCapabilitiesAndOfflineHtmlBridgeRoundTrip() throws {
        _ = NSApplication.shared
        let controller = WebViewShowcaseController(isolated: true, autoStartDemo: false)

        let caps = try XCTUnwrap(controller.capabilities)
        XCTAssertTrue(caps.supported)
        XCTAssertTrue(caps.supportsEvaluateScript)
        XCTAssertTrue(caps.supportsPostMessage)
        XCTAssertTrue(caps.supportsHistoryQuery)
        XCTAssertTrue(caps.supportsLoadHtml)

        let sid = try XCTUnwrap(controller.createSession(initialUrl: ""))
        XCTAssertGreaterThan(sid, 0)
        XCTAssertEqual(nv_webview_apple_session_count(controller.registryRef), 1)

        controller.loadDemoHtml(secondary: false)
        let loaded = pumpRunLoopUntil {
            controller.events.contains(where: { $0.kind == .loadEnd })
        }
        XCTAssertTrue(loaded, "Expected wire-decoded loadEnd event from local WKWebView loadHtml")
        XCTAssertTrue(controller.events.contains(where: { $0.kind == .loadStart }))

        // Evaluate document.title offline against the real WKWebView DOM.
        controller.evaluateScript("document.title")
        let titleDone = pumpRunLoopUntil { !controller.isEvaluating }
        XCTAssertTrue(titleDone)
        XCTAssertEqual(controller.lastEvalResult, "NativeView WebView Showcase")

        // Native -> JS postMessage delivers a real MessageEvent into the document.
        controller.postMessage("ping-offline-swift")
        XCTAssertEqual(controller.postedMessageCount, 1)

        // WKWebView evaluates postMessage and the follow-up evaluateScript in FIFO order on the page.
        controller.evaluateScript("window.__nvLastMessage")
        XCTAssertTrue(pumpRunLoopUntil { !controller.isEvaluating })
        XCTAssertEqual(controller.lastEvalResult, "ping-offline-swift")

        // JS -> Native bridge invokes webkit.messageHandlers.nv and emits wire-decoded message event.
        controller.evaluateScript("window.webkit.messageHandlers.nv.postMessage('hello-from-js'); 'dispatched'")
        let gotJsMsg = pumpRunLoopUntil {
            controller.receivedMessageCount == 1 && !controller.isEvaluating
        }
        XCTAssertTrue(gotJsMsg, "Expected wire-decoded WebViewMessageEvent from JS bridge")
        XCTAssertEqual(controller.lastPageMessage, "hello-from-js")
        XCTAssertEqual(controller.lastEvalResult, "dispatched")

        controller.closeSession()
        XCTAssertEqual(controller.sessionId, 0)
        XCTAssertEqual(nv_webview_apple_session_count(controller.registryRef), 0)
    }

    @MainActor
    func testSecurityProbesRejectWithInvalidArgWithoutDisturbingActiveSession() throws {
        _ = NSApplication.shared
        let controller = WebViewShowcaseController(isolated: true, autoStartDemo: false)
        let sid = try XCTUnwrap(controller.createSession(initialUrl: "about:blank"))
        let loaded = pumpRunLoopUntil {
            controller.events.contains(where: { $0.kind == .loadEnd })
        }
        XCTAssertTrue(loaded)

        let expectedStatus = "status \(ModStatus.invalidArg.rawValue)"
        for probe in SecurityProbe.allCases {
            controller.runSecurityProbe(probe)
            let err = try XCTUnwrap(controller.lastError, "Expected rejection for \(probe.label)")
            XCTAssertTrue(err.contains("InvalidArg"), "Expected InvalidArg for \(probe.label), got \(err)")
            XCTAssertTrue(err.contains(expectedStatus), "Expected \(expectedStatus) for \(probe.label), got \(err)")
        }

        // Active session and current URL remain intact after every rejection probe.
        XCTAssertEqual(controller.sessionId, sid)
        controller.refreshNavigationState(recordLog: false)
        XCTAssertEqual(controller.currentUrl, "about:blank")
    }

    @MainActor
    func testHistoryPolicyAndLiveHostViewMountLifecycle() throws {
        _ = NSApplication.shared
        let controller = WebViewShowcaseController(isolated: true, autoStartDemo: false)
        let sid = try XCTUnwrap(controller.createSession(initialUrl: "about:blank"))
        XCTAssertTrue(pumpRunLoopUntil { controller.events.contains(where: { $0.kind == .loadEnd }) })

        // Mount into a real NSWindow using NativeViewWebViewSwiftUI's NvWebViewHostView.
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 220),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        let hostView = NvWebViewHostView(frame: NSRect(x: 0, y: 0, width: 320, height: 220), registry: controller.registryRef)
        window.contentView = hostView
        hostView.apply(sessionId: sid, scrollEnabled: true, cornerRadius: 10)
        XCTAssertTrue(hostView.nvAttached)

        controller.refreshNavigationState(recordLog: false)
        XCTAssertEqual(controller.navigationState?.attached, true)

        // Disable back/forward policy and verify goBack returns PermissionDenied (-3).
        controller.setAllowsBackForward(false)
        XCTAssertFalse(controller.allowsBackForward)
        controller.goBack()
        let denied = try XCTUnwrap(controller.lastError)
        XCTAssertTrue(denied.contains("PermissionDenied"))
        XCTAssertTrue(denied.contains("status \(ModStatus.permissionDenied.rawValue)"))

        // Re-enable back/forward policy and verify goBack/goForward succeed without error.
        controller.setAllowsBackForward(true)
        controller.goBack()
        XCTAssertNil(controller.lastError)
        controller.goForward()
        XCTAssertNil(controller.lastError)

        hostView.detachSession()
        window.contentView = nil
        controller.refreshNavigationState(recordLog: false)
        XCTAssertEqual(controller.navigationState?.attached, false)

        controller.closeSession()
        XCTAssertEqual(controller.sessionId, 0)
    }
}
