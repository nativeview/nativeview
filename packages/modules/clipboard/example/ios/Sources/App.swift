import ShowcaseKit
import SwiftUI

@main
struct NvClipboardShowcaseApp: App {
    @StateObject private var controller = ClipboardShowcaseController()

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                ClipboardShowcaseView(controller: controller)
                    .navigationTitle("NV Clipboard")
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
    }
}
