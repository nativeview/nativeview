import ShowcaseKit
import SwiftUI

@main
struct NvNotificationsShowcaseApp: App {
    @StateObject private var controller = NotificationsShowcaseController()

    var body: some Scene {
        WindowGroup {
            NotificationsShowcaseView(controller: controller)
        }
    }
}
