// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AppSceneShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "AppSceneShowcaseApp", targets: ["AppSceneShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewAppSceneApple", package: "app-scene"),
                .product(name: "AppSceneHybridAbi", package: "app-scene"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "AppSceneShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewAppSceneApple", package: "app-scene"),
            ],
            path: "Sources/AppSceneShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewAppSceneApple", package: "app-scene"),
                .product(name: "AppSceneHybridAbi", package: "app-scene"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
