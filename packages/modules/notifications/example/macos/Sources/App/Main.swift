import AppKit
import ShowcaseKit
import SwiftUI

@main
struct NotificationsShowcaseApp: App {
    @StateObject private var controller = NotificationsShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Notifications Showcase") {
            NotificationsShowcaseView(controller: controller)
        }
    }
}
