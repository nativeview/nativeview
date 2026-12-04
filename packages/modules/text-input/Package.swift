// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveTextInputApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveTextInputApple", targets: ["NveTextInputApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveTextInputApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveTextInputApple"
        ),
        .testTarget(
            name: "NveTextInputAppleTests",
            dependencies: [
                "NveTextInputApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveTextInputAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
