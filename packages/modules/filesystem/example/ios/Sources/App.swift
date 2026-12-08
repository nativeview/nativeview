import ShowcaseKit
import SwiftUI

@main
struct NvFilesystemShowcaseApp: App {
    @StateObject private var controller = FilesystemShowcaseController()

    var body: some Scene {
        WindowGroup {
            FilesystemShowcaseView(controller: controller)
                .onAppear {
                    controller.queryAllStandardPaths()
                    controller.refreshWorkspace()
                }
        }
    }
}
