import ShowcaseKit
import SwiftUI

@main
struct NotificationsShowcaseApp: App {
    @StateObject private var controller = NotificationsShowcaseController()

    var body: some Scene {
        WindowGroup("NativeView Notifications Showcase") {
            NotificationsShowcaseView(controller: controller)
        }
    }
}
