import ShowcaseKit
import SwiftUI

@main
struct NvSecureStoreShowcaseApp: App {
    @StateObject private var controller = SecureStoreShowcaseController(initialMode: .appleKeychain)

    var body: some Scene {
        WindowGroup {
            SecureStoreShowcaseView(controller: controller)
        }
    }
}
