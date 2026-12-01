// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveSystemEnvApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveSystemEnvApple", targets: ["NveSystemEnvApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SystemEnvHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SystemEnvHybridAbi"
        ),
        .target(
            name: "NveSystemEnvAppleCore",
            path: "apple/Sources/NveSystemEnvAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
                .linkedFramework("WatchKit", .when(platforms: [.watchOS])),
            ]
        ),
        .target(
            name: "NveSystemEnvApple",
            dependencies: [
                "SystemEnvHybridAbi",
                "NveSystemEnvAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveSystemEnvApple"
        ),
        .testTarget(
            name: "NveSystemEnvAppleTests",
            dependencies: [
                "NveSystemEnvApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveSystemEnvAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
