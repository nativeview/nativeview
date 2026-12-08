// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AdaptivePaintShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "AdaptivePaintShowcaseApp", targets: ["AdaptivePaintShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "AdaptivePaintShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/AdaptivePaintShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
