import AppKit
import ShowcaseKit
import SwiftUI

@main
struct DesktopMenuShowcaseApp: App {
    @StateObject private var controller = DesktopMenuShowcaseController(applyToNSApp: true)

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Desktop Menu Showcase") {
            DesktopMenuShowcaseView(controller: controller)
                .frame(minWidth: 760, minHeight: 580)
        }
    }
}
