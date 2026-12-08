import AppKit
import ShowcaseKit
import SwiftUI

@main
struct StorageShowcaseApp: App {
    @StateObject private var controller: StorageShowcaseController

    init() {
        let pool: StorageDriverPool
        do {
            pool = try StorageDriverPool()
        } catch {
            fatalError("Failed to initialize AppleStorageHost suite: \(error)")
        }
        _controller = StateObject(wrappedValue: StorageShowcaseController(pool: pool, initialMode: .userDefaultsSuite))
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("NativeView Storage Showcase") {
            StorageShowcaseView(controller: controller)
                .frame(minWidth: 760, minHeight: 600)
        }
    }
}
