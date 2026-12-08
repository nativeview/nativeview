import ShowcaseKit
import SwiftUI

@main
struct LinkingShowcaseApp: App {
    @StateObject private var controller = LinkingShowcaseController()

    var body: some Scene {
        WindowGroup("NativeView Linking Showcase") {
            LinkingShowcaseView(controller: controller)
        }
    }
}
