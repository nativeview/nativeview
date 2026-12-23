// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CanvasShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "CanvasShowcaseApp", targets: ["CanvasShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/watchos"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewCanvasWatchOS", package: "canvas"),
                .product(name: "NativeViewCanvasApple", package: "canvas"),
                .product(name: "NativeViewCanvasAppleCore", package: "canvas"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "CanvasShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/CanvasShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewCanvasWatchOS", package: "canvas"),
                .product(name: "NativeViewCanvasApple", package: "canvas"),
                .product(name: "NativeViewCanvasAppleCore", package: "canvas"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
