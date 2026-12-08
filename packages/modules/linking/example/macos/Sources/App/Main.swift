import AppKit
import ShowcaseKit
import SwiftUI

@main
struct LinkingShowcaseApp: App {
    @StateObject private var controller = LinkingShowcaseController()

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Linking Showcase") {
            LinkingShowcaseView(controller: controller)
                .onOpenURL { url in
                    controller.receiveSystemOpenUrl(url)
                }
        }
    }
}
