// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewDateTextApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewDateTextApple", targets: ["NativeViewDateTextApple"]),
        .library(name: "NativeViewDateTextWatchOS", targets: ["NativeViewDateTextWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewDateTextApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDateTextApple"
        ),
        .target(
            name: "NativeViewDateTextWatchOS",
            dependencies: [
                "NativeViewDateTextApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewDateTextWatchOS"
        ),
        .testTarget(
            name: "NativeViewDateTextAppleTests",
            dependencies: [
                "NativeViewDateTextApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewDateTextAppleTests"
        ),
        .testTarget(
            name: "NativeViewDateTextWatchOSTests",
            dependencies: [
                "NativeViewDateTextWatchOS",
                "NativeViewDateTextApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewDateTextWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
