import AppKit
import ShowcaseKit
import SwiftUI

@main
struct ClipboardShowcaseApp: App {
    @StateObject private var controller = ClipboardShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Clipboard Showcase") {
            ClipboardShowcaseView(controller: controller)
        }
    }
}
