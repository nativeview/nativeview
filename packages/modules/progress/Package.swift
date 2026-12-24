// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewProgressApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewProgressApple", targets: ["NativeViewProgressApple"]),
        .library(name: "NativeViewProgressWatchOS", targets: ["NativeViewProgressWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewProgressApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewProgressApple"
        ),
        .target(
            name: "NativeViewProgressWatchOS",
            dependencies: [
                "NativeViewProgressApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewProgressWatchOS"
        ),
        .testTarget(
            name: "NativeViewProgressAppleTests",
            dependencies: [
                "NativeViewProgressApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewProgressAppleTests"
        ),
        .testTarget(
            name: "NativeViewProgressWatchOSTests",
            dependencies: [
                "NativeViewProgressWatchOS",
                "NativeViewProgressApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewProgressWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
