// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AssetsShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "AssetsShowcaseApp", targets: ["AssetsShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewAssetsAppleCore", package: "assets"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "AssetsShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/AssetsShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewAssetsAppleCore", package: "assets"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
