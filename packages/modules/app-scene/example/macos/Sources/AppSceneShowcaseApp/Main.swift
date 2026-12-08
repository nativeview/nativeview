import AppKit
import ShowcaseKit
import SwiftUI

@MainActor
private final class ShowcaseAppDelegate: NSObject, NSApplicationDelegate {
    let controller = AppSceneShowcaseController()

    func applicationDidFinishLaunching(_ notification: Notification) {
        _ = notification
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    func applicationWillTerminate(_ notification: Notification) {
        _ = notification
        controller.shutdown()
    }
}

@main
struct AppSceneShowcaseApp: App {
    @NSApplicationDelegateAdaptor(ShowcaseAppDelegate.self) private var appDelegate

    var body: some Scene {
        WindowGroup("NativeView App Scene Showcase") {
            AppSceneShowcaseView(controller: appDelegate.controller)
                .frame(minWidth: 860, minHeight: 680)
        }
    }
}
