// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveProgressApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveProgressApple", targets: ["NveProgressApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveProgressApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveProgressApple"
        ),
        .testTarget(
            name: "NveProgressAppleTests",
            dependencies: [
                "NveProgressApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveProgressAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
