// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveChartsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveChartsApple", targets: ["NveChartsApple"]),
        .library(name: "NveChartsSwiftUI", targets: ["NveChartsSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NveChartsApple",
            dependencies: [
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Sources/NveChartsApple"
        ),
        .target(
            name: "NveChartsSwiftUI",
            dependencies: [
                "NveChartsApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NveChartsSwiftUI"
        ),
        .testTarget(
            name: "NveChartsAppleTests",
            dependencies: [
                "NveChartsApple",
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveChartsAppleTests"
        ),
        .testTarget(
            name: "NveChartsSwiftUITests",
            dependencies: [
                "NveChartsSwiftUI",
                "NveChartsApple",
                .product(name: "NveSwiftUI", package: "swiftui"),
                .product(name: "NveSwiftUITestSupport", package: "swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NveChartsSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
