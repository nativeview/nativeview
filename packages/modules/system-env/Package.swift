// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSystemEnvApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSystemEnvApple", targets: ["NativeViewSystemEnvApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SystemEnvHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SystemEnvHybridAbi"
        ),
        .target(
            name: "NativeViewSystemEnvAppleCore",
            path: "apple/Sources/NativeViewSystemEnvAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
                .linkedFramework("WatchKit", .when(platforms: [.watchOS])),
            ]
        ),
        .target(
            name: "NativeViewSystemEnvApple",
            dependencies: [
                "SystemEnvHybridAbi",
                "NativeViewSystemEnvAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSystemEnvApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewSystemEnvAppleTests",
            dependencies: [
                "NativeViewSystemEnvApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewSystemEnvAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
