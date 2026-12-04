// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMediaFit",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMediaFit", targets: ["NativeViewMediaFit"]),
    ],
    targets: [
        .target(
            name: "NativeViewMediaFit",
            path: "apple/Sources/NativeViewMediaFit"
        ),
        .testTarget(
            name: "NativeViewMediaFitTests",
            dependencies: ["NativeViewMediaFit"],
            path: "apple/Tests/NativeViewMediaFitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
