import ShowcaseKit
import SwiftUI

@main
struct NvWebViewShowcaseApp: App {
    @StateObject private var controller = WebViewShowcaseController(autoStartDemo: true)

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                WebViewShowcaseView(controller: controller)
                    .navigationTitle("NV WebView")
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
    }
}
