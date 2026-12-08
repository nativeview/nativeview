import ShowcaseKit
import SwiftUI

@main
struct FilesystemShowcaseApp: App {
    @StateObject private var controller = FilesystemShowcaseController()

    var body: some Scene {
        WindowGroup("NativeView Filesystem Showcase") {
            FilesystemShowcaseView(controller: controller)
                .onAppear {
                    controller.queryAllStandardPaths()
                    controller.refreshWorkspace()
                }
        }
    }
}
