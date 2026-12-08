import AppKit
import ShowcaseKit
import SwiftUI

@main
struct SecureStoreShowcaseApp: App {
    @StateObject private var controller = SecureStoreShowcaseController(initialMode: .appleKeychain)

    init() {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Secure Store Showcase") {
            SecureStoreShowcaseView(controller: controller)
                .frame(minWidth: 720, minHeight: 560)
        }
    }
}
