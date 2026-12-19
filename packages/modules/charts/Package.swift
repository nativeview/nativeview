// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewChartsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewChartsApple", targets: ["NativeViewChartsApple"]),
        .library(name: "NativeViewChartsSwiftUI", targets: ["NativeViewChartsSwiftUI"]),
        .library(name: "NativeViewChartsDirect", targets: ["NativeViewChartsDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "ChartsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/ChartsHybridAbi"
        ),
        .target(
            name: "NativeViewChartsDirect",
            dependencies: [
                "ChartsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewChartsDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewChartsApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewChartsApple"
        ),
        .target(
            name: "NativeViewChartsSwiftUI",
            dependencies: [
                "NativeViewChartsApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewChartsSwiftUI"
        ),
        .testTarget(
            name: "NativeViewChartsDirectTests",
            dependencies: [
                "NativeViewChartsDirect",
                "ChartsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewChartsDirectTests"
        ),
        .testTarget(
            name: "NativeViewChartsAppleTests",
            dependencies: [
                "NativeViewChartsApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewChartsAppleTests"
        ),
        .testTarget(
            name: "NativeViewChartsSwiftUITests",
            dependencies: [
                "NativeViewChartsSwiftUI",
                "NativeViewChartsApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewChartsSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
