import AppKit
import ShowcaseKit
import SwiftUI

@main
struct WebViewShowcaseApp: App {
    @StateObject private var controller = WebViewShowcaseController(autoStartDemo: true)

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView WebView Showcase") {
            WebViewShowcaseView(controller: controller)
        }
        .defaultSize(width: 1120, height: 760)
    }
}
