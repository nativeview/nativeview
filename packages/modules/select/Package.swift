// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSelectApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSelectApple", targets: ["NativeViewSelectApple"]),
        .library(name: "NativeViewSelectWatchOS", targets: ["NativeViewSelectWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSelectApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSelectApple"
        ),
        .target(
            name: "NativeViewSelectWatchOS",
            dependencies: [
                "NativeViewSelectApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewSelectWatchOS"
        ),
        .testTarget(
            name: "NativeViewSelectAppleTests",
            dependencies: [
                "NativeViewSelectApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSelectAppleTests"
        ),
        .testTarget(
            name: "NativeViewSelectWatchOSTests",
            dependencies: [
                "NativeViewSelectWatchOS",
                "NativeViewSelectApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewSelectWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
