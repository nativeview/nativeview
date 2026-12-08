import AppKit
import ShowcaseUI
import SwiftUI

@main
struct BlurShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Blur Showcase") {
            BlurShowcaseView()
                .frame(minWidth: 720, minHeight: 590)
        }
        .defaultSize(width: 780, height: 640)
    }
}
