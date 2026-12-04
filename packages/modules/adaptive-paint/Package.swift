// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewAdaptivePaintApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAdaptivePaintApple", targets: ["NativeViewAdaptivePaintApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewAdaptivePaintApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAdaptivePaintApple"
        ),
        .testTarget(
            name: "NativeViewAdaptivePaintAppleTests",
            dependencies: [
                "NativeViewAdaptivePaintApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewAdaptivePaintAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
