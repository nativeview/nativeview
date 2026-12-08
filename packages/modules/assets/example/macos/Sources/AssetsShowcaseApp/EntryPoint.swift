import ShowcaseKit
import SwiftUI

@main
struct AssetsShowcaseApp: App {
    @StateObject private var model: ShowcaseModel

    init() {
        do {
            let bridge = try BundleBridge()
            _model = StateObject(wrappedValue: ShowcaseModel(bridge: bridge))
        } catch {
            fatalError("Failed to initialize Assets showcase bundle: \(error)")
        }
    }

    var body: some Scene {
        WindowGroup("NativeView Assets Showcase") {
            StageView(model: model)
        }
    }
}
