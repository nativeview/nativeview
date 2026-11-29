// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveLinkingApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveLinkingApple", targets: ["NveLinkingApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "LinkingHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/LinkingHybridAbi"
        ),
        .target(
            name: "NveLinkingApple",
            dependencies: [
                "LinkingHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveLinkingApple"
        ),
        .testTarget(
            name: "NveLinkingAppleTests",
            dependencies: ["NveLinkingApple", .product(name: "CNveAbi", package: "host-swift")],
            path: "apple/Tests/NveLinkingAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
