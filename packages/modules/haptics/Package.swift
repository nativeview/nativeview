// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewHapticsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewHapticsApple", targets: ["NativeViewHapticsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "HapticsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/HapticsHybridAbi"
        ),
        .target(
            name: "NativeViewHapticsAppleCore",
            path: "apple/Sources/NativeViewHapticsAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS])),
                .linkedFramework("WatchKit", .when(platforms: [.watchOS])),
            ]
        ),
        .target(
            name: "NativeViewHapticsApple",
            dependencies: [
                "HapticsHybridAbi",
                "NativeViewHapticsAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewHapticsApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewHapticsAppleTests",
            dependencies: [
                "NativeViewHapticsApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewHapticsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
