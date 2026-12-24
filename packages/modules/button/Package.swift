// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewButtonApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewButtonApple", targets: ["NativeViewButtonApple"]),
        .library(name: "NativeViewButtonWatchOS", targets: ["NativeViewButtonWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewButtonApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewButtonApple"
        ),
        .target(
            name: "NativeViewButtonWatchOS",
            dependencies: [
                "NativeViewButtonApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewButtonWatchOS"
        ),
        .testTarget(
            name: "NativeViewButtonAppleTests",
            dependencies: [
                "NativeViewButtonApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewButtonAppleTests"
        ),
        .testTarget(
            name: "NativeViewButtonWatchOSTests",
            dependencies: [
                "NativeViewButtonWatchOS",
                "NativeViewButtonApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
            ],
            path: "watchos/Tests/NativeViewButtonWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
