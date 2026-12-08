import AppKit
import ShowcaseKit
import SwiftUI

@main
struct SvgShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView SVG Showcase") {
            SvgShowcaseView()
                .frame(minWidth: 700, minHeight: 560)
        }
        .defaultSize(width: 760, height: 600)
    }
}
