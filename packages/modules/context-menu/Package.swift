// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewContextMenuApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewContextMenuApple", targets: ["NativeViewContextMenuApple"]),
        .library(name: "NativeViewContextMenuWatchOS", targets: ["NativeViewContextMenuWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewContextMenuApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewContextMenuApple"
        ),
        .target(
            name: "NativeViewContextMenuWatchOS",
            dependencies: [
                "NativeViewContextMenuApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewContextMenuWatchOS"
        ),
        .testTarget(
            name: "NativeViewContextMenuAppleTests",
            dependencies: [
                "NativeViewContextMenuApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewContextMenuAppleTests"
        ),
        .testTarget(
            name: "NativeViewContextMenuWatchOSTests",
            dependencies: [
                "NativeViewContextMenuWatchOS",
                "NativeViewContextMenuApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewContextMenuWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
