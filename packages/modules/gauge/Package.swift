// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveGaugeApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveGaugeApple", targets: ["NveGaugeApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveGaugeApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveGaugeApple"
        ),
        .testTarget(
            name: "NveGaugeAppleTests",
            dependencies: [
                "NveGaugeApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveGaugeAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
