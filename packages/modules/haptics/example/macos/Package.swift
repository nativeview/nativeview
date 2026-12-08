// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HapticsShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseUI", targets: ["ShowcaseUI"]),
        .executable(name: "HapticsShowcaseApp", targets: ["ShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseUI",
            dependencies: [
                .product(name: "NativeViewHapticsApple", package: "haptics"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseUI"
        ),
        .executableTarget(
            name: "ShowcaseApp",
            dependencies: ["ShowcaseUI"],
            path: "Sources/ShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseTests",
            dependencies: [
                "ShowcaseUI",
                .product(name: "NativeViewHapticsApple", package: "haptics"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
