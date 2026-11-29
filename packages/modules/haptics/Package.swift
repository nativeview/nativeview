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
            name: "NveHapticsApple",
            dependencies: [
                "HapticsHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveHapticsApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
