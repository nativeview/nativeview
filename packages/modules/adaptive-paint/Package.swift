// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveAdaptivePaintApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveAdaptivePaintApple", targets: ["NveAdaptivePaintApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveAdaptivePaintApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveAdaptivePaintApple"
        ),
        .testTarget(
            name: "NveAdaptivePaintAppleTests",
            dependencies: [
                "NveAdaptivePaintApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveAdaptivePaintAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
