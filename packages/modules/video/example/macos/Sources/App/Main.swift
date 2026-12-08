import AppKit
import ShowcaseKit
import SwiftUI

@main
struct VideoShowcaseApp: App {
    @StateObject private var controller = VideoShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Video Showcase") {
            VideoShowcaseView(controller: controller)
        }
    }
}
