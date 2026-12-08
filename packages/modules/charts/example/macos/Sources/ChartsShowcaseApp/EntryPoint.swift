import AppKit
import ShowcaseKit
import SwiftUI

@main
struct ChartsShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Charts Showcase") {
            ChartsShowcaseView()
                .frame(minWidth: 740, minHeight: 560)
        }
        .defaultSize(width: 800, height: 610)
    }
}
