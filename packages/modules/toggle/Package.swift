// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewToggleApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewToggleApple", targets: ["NativeViewToggleApple"]),
        .library(name: "NativeViewToggleWatchOS", targets: ["NativeViewToggleWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewToggleApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewToggleApple"
        ),
        .target(
            name: "NativeViewToggleWatchOS",
            dependencies: [
                "NativeViewToggleApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewToggleWatchOS"
        ),
        .testTarget(
            name: "NativeViewToggleAppleTests",
            dependencies: [
                "NativeViewToggleApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewToggleAppleTests"
        ),
        .testTarget(
            name: "NativeViewToggleWatchOSTests",
            dependencies: [
                "NativeViewToggleWatchOS",
                "NativeViewToggleApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewToggleWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
