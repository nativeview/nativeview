import ShowcaseKit
import SwiftUI

@main
struct MediaFitShowcaseApp: App {
    @StateObject private var model = ShowcaseModel()

    var body: some Scene {
        WindowGroup("NativeView Media Fit Showcase") {
            StageView(model: model)
        }
    }
}
