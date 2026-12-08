import AppKit
import ShowcaseKit
import SwiftUI

@main
struct AppSceneShowcaseApp: App {
    @StateObject private var controller = AppSceneShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView App Scene Showcase") {
            AppSceneShowcaseView(controller: controller)
                .frame(minWidth: 860, minHeight: 680)
        }
    }
}
