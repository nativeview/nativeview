// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewGaugeApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewGaugeApple", targets: ["NativeViewGaugeApple"]),
        .library(name: "NativeViewGaugeWatchOS", targets: ["NativeViewGaugeWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewGaugeApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewGaugeApple"
        ),
        .target(
            name: "NativeViewGaugeWatchOS",
            dependencies: [
                "NativeViewGaugeApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewGaugeWatchOS"
        ),
        .testTarget(
            name: "NativeViewGaugeAppleTests",
            dependencies: [
                "NativeViewGaugeApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewGaugeAppleTests"
        ),
        .testTarget(
            name: "NativeViewGaugeWatchOSTests",
            dependencies: [
                "NativeViewGaugeWatchOS",
                "NativeViewGaugeApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewGaugeWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
