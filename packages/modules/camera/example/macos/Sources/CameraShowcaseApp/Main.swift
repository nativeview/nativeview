import AppKit
import ShowcaseKit
import SwiftUI

@MainActor
final class CameraShowcaseAppDelegate: NSObject, NSApplicationDelegate {
    weak var controller: CameraShowcaseController?

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) {
        controller?.shutdown()
    }
}

@main
struct CameraShowcaseApp: App {
    @NSApplicationDelegateAdaptor(CameraShowcaseAppDelegate.self) private var appDelegate
    @StateObject private var controller = CameraShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        Window("NativeView Camera Showcase", id: "main") {
            CameraShowcaseView(controller: controller)
                .frame(minWidth: 960, minHeight: 680)
                .onAppear {
                    appDelegate.controller = controller
                }
                .onDisappear {
                    controller.shutdown()
                }
        }
    }
}
