import AppKit
import ShowcaseKit
import SwiftUI

@main
struct CanvasShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Canvas Showcase") {
            CanvasShowcaseView()
                .frame(minWidth: 700, minHeight: 560)
        }
        .defaultSize(width: 760, height: 610)
    }
}
