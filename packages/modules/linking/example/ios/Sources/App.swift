import ShowcaseKit
import SwiftUI

@main
struct NvLinkingShowcaseApp: App {
    @StateObject private var controller = LinkingShowcaseController()

    var body: some Scene {
        WindowGroup {
            LinkingShowcaseView(controller: controller)
                .onOpenURL { url in
                    controller.receiveSystemOpenUrl(url)
                }
        }
    }
}
