import AppKit
import ShowcaseKit
import SwiftUI

@main
struct ImageShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Image Showcase") {
            ImageShowcaseView()
                .frame(minWidth: 780, minHeight: 620)
        }
        .defaultSize(width: 820, height: 660)
    }
}
