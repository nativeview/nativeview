// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSegmentedControlApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSegmentedControlApple", targets: ["NativeViewSegmentedControlApple"]),
        .library(name: "NativeViewSegmentedControlWatchOS", targets: ["NativeViewSegmentedControlWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSegmentedControlApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSegmentedControlApple"
        ),
        .target(
            name: "NativeViewSegmentedControlWatchOS",
            dependencies: [
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewSegmentedControlWatchOS"
        ),
        .testTarget(
            name: "NativeViewSegmentedControlAppleTests",
            dependencies: [
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSegmentedControlAppleTests"
        ),
        .testTarget(
            name: "NativeViewSegmentedControlWatchOSTests",
            dependencies: [
                "NativeViewSegmentedControlWatchOS",
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewSegmentedControlWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
