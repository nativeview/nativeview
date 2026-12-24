// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSliderApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSliderApple", targets: ["NativeViewSliderApple"]),
        .library(name: "NativeViewSliderWatchOS", targets: ["NativeViewSliderWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSliderApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSliderApple"
        ),
        .target(
            name: "NativeViewSliderWatchOS",
            dependencies: [
                "NativeViewSliderApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewSliderWatchOS"
        ),
        .testTarget(
            name: "NativeViewSliderAppleTests",
            dependencies: [
                "NativeViewSliderApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSliderAppleTests"
        ),
        .testTarget(
            name: "NativeViewSliderWatchOSTests",
            dependencies: [
                "NativeViewSliderWatchOS",
                "NativeViewSliderApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewSliderWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
