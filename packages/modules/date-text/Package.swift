// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveDateTextApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveDateTextApple", targets: ["NveDateTextApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveDateTextApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveDateTextApple"
        ),
        .testTarget(
            name: "NveDateTextAppleTests",
            dependencies: [
                "NveDateTextApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveDateTextAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
