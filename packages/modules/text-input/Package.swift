// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewTextInputApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewTextInputApple", targets: ["NativeViewTextInputApple"]),
        .library(name: "NativeViewTextInputWatchOS", targets: ["NativeViewTextInputWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewTextInputApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewTextInputApple"
        ),
        .target(
            name: "NativeViewTextInputWatchOS",
            dependencies: [
                "NativeViewTextInputApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewTextInputWatchOS"
        ),
        .testTarget(
            name: "NativeViewTextInputAppleTests",
            dependencies: [
                "NativeViewTextInputApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewTextInputAppleTests"
        ),
        .testTarget(
            name: "NativeViewTextInputWatchOSTests",
            dependencies: [
                "NativeViewTextInputWatchOS",
                "NativeViewTextInputApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
            ],
            path: "watchos/Tests/NativeViewTextInputWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
