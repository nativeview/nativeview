import Foundation
import NativeViewHost
import NativeViewWebViewApple

@main
struct WebViewSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.registerProvider(
            AppleWebViewHost(isolated: true),
            for: WebViewDirectConstants.serviceId
        )

        // #region quickstart
        let webview = WebViewClient()
        let caps = try webview.capabilities()

        var state: WebViewNavigationState?
        if caps.supported {
            let sid = try webview.createSession(
                WebViewConfig(initialUrl: "https://example.com/", allowsBackForward: true, javascriptEnabled: true)
            )
            state = try webview.navigationState(sid)
            try webview.closeSession(sid)
        }
        // #endregion quickstart

        precondition(caps.supported && state != nil)
        print("Swift WebViewClient example passed: supported=\(caps.supported)")
    }
}
