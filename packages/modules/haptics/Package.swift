// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveHapticsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveHapticsApple", targets: ["NveHapticsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "HapticsHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/HapticsHybridAbi"
        ),
        .target(
            name: "NveHapticsAppleCore",
            path: "apple/Sources/NveHapticsAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS])),
                .linkedFramework("WatchKit", .when(platforms: [.watchOS])),
            ]
        ),
        .target(
            name: "NveHapticsApple",
            dependencies: [
                "HapticsHybridAbi",
                "NveHapticsAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveHapticsApple"
        ),
        .testTarget(
            name: "NveHapticsAppleTests",
            dependencies: [
                "NveHapticsApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveHapticsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
