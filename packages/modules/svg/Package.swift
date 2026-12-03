// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveSvgApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveSvgApple", targets: ["NveSvgApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveSvgApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveSvgApple"
        ),
        .testTarget(
            name: "NveSvgAppleTests",
            dependencies: [
                "NveSvgApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveSvgAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
