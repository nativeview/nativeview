import AppKit
import ShowcaseKit
import SwiftUI

@main
struct GaugeShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Gauge Showcase") {
            GaugeShowcaseView()
                .frame(minWidth: 700, minHeight: 540)
        }
        .defaultSize(width: 760, height: 580)
    }
}
