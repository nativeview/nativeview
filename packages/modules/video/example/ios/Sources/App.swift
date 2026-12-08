import ShowcaseKit
import SwiftUI

@main
struct VideoShowcaseIOSApp: App {
    @StateObject private var controller = VideoShowcaseController()

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                VideoShowcaseView(controller: controller)
                    .navigationTitle("NV Video Showcase")
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
    }
}
