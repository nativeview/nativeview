import ShowcaseKit
import SwiftUI

@main
struct AdaptivePaintShowcaseApp: App {
    @StateObject private var model = ShowcaseModel()

    var body: some Scene {
        WindowGroup("NativeView Adaptive Paint Showcase") {
            StageView(model: model)
        }
    }
}
