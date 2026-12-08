import ShowcaseKit
import SwiftUI

@main
struct ClipboardShowcaseApp: App {
    @StateObject private var controller = ClipboardShowcaseController()

    var body: some Scene {
        WindowGroup("NativeView Clipboard Showcase") {
            ClipboardShowcaseView(controller: controller)
        }
    }
}
