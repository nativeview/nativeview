// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveToggleApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveToggleApple", targets: ["NveToggleApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NveToggleApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveToggleApple"
        ),
        .testTarget(
            name: "NveToggleAppleTests",
            dependencies: [
                "NveToggleApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveToggleAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
