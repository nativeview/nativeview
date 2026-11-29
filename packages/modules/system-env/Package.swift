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
            name: "NveSystemEnvApple",
            dependencies: [
                "SystemEnvHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveSystemEnvApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
