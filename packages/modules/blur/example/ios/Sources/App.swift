import ShowcaseUI
import SwiftUI

@main
struct BlurShowcaseIOSApp: App {
    var body: some Scene {
        WindowGroup {
            NavigationStack {
                BlurShowcaseView()
                    .navigationTitle("NV Blur Showcase")
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
    }
}
