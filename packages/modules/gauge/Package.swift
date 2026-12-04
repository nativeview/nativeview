// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveGaugeApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveGaugeApple", targets: ["NveGaugeApple"]),
        .library(name: "NveGaugeSwiftUI", targets: ["NveGaugeSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveGaugeApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveGaugeApple"
        ),
        .target(
            name: "NveGaugeSwiftUI",
            dependencies: [
                "NveGaugeApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveGaugeSwiftUI"
        ),
        .testTarget(
            name: "NveGaugeAppleTests",
            dependencies: [
                "NveGaugeApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveGaugeAppleTests"
        ),
        .testTarget(
            name: "NveGaugeSwiftUITests",
            dependencies: [
                "NveGaugeSwiftUI",
                "NveGaugeApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveGaugeSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
