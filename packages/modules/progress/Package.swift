// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveProgressApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveProgressApple", targets: ["NveProgressApple"]),
        .library(name: "NveProgressSwiftUI", targets: ["NveProgressSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveProgressApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveProgressApple"
        ),
        .target(
            name: "NveProgressSwiftUI",
            dependencies: [
                "NveProgressApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveProgressSwiftUI"
        ),
        .testTarget(
            name: "NveProgressAppleTests",
            dependencies: [
                "NveProgressApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveProgressAppleTests"
        ),
        .testTarget(
            name: "NveProgressSwiftUITests",
            dependencies: [
                "NveProgressSwiftUI",
                "NveProgressApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveProgressSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
