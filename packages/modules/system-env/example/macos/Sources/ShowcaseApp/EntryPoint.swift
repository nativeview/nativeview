import AppKit
import ShowcaseUI
import SwiftUI

@main
struct SystemEnvShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView SystemEnv Showcase") {
            SystemEnvShowcaseView()
                .frame(minWidth: 780, minHeight: 680)
        }
        .defaultSize(width: 880, height: 760)
    }
}
