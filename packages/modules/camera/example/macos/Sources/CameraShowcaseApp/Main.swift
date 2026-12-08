import AppKit
import ShowcaseKit
import SwiftUI

@main
struct CameraShowcaseApp: App {
    @StateObject private var controller = CameraShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Camera Showcase") {
            CameraShowcaseView(controller: controller)
                .frame(minWidth: 960, minHeight: 680)
                .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in
                    controller.shutdown()
                }
        }
    }
}
