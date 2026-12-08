import AppKit
import ShowcaseKit
import SwiftUI

@main
struct ShaderShowcaseApp: App {
    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Shader Showcase") {
            ShaderShowcaseView()
                .frame(minWidth: 700, minHeight: 640)
        }
        .defaultSize(width: 760, height: 700)
    }
}
