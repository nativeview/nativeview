import AppKit
import ShowcaseUI
import SwiftUI

@main
struct HapticsShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Haptics Showcase") {
            HapticsShowcaseView()
                .frame(minWidth: 740, minHeight: 620)
        }
        .defaultSize(width: 800, height: 700)
    }
}
