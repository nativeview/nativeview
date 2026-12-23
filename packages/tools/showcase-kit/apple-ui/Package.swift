// swift-tools-version: 6.0
import PackageDescription

// SwiftUI chrome shared by the module example apps (`packages/modules/*/example/macos`).
let package = Package(
    name: "NativeViewShowcase",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewShowcase", targets: ["NativeViewShowcase"]),
    ],
    targets: [
        .target(name: "NativeViewShowcase"),
    ],
    swiftLanguageModes: [.v6]
)
