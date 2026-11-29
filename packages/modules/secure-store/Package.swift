// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveSecureStoreApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveSecureStoreApple", targets: ["NveSecureStoreApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SecureStoreHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SecureStoreHybridAbi"
        ),
        .target(
            name: "NveSecureStoreApple",
            dependencies: [
                "SecureStoreHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveSecureStoreApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
