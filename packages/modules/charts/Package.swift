// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveChartsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveChartsApple", targets: ["NveChartsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveChartsApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveChartsApple"
        ),
        .testTarget(
            name: "NveChartsAppleTests",
            dependencies: [
                "NveChartsApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveChartsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
