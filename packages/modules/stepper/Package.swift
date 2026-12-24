// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewStepperApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewStepperApple", targets: ["NativeViewStepperApple"]),
        .library(name: "NativeViewStepperWatchOS", targets: ["NativeViewStepperWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewStepperApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewStepperApple"
        ),
        .target(
            name: "NativeViewStepperWatchOS",
            dependencies: [
                "NativeViewStepperApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewStepperWatchOS"
        ),
        .testTarget(
            name: "NativeViewStepperAppleTests",
            dependencies: [
                "NativeViewStepperApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewStepperAppleTests"
        ),
        .testTarget(
            name: "NativeViewStepperWatchOSTests",
            dependencies: [
                "NativeViewStepperWatchOS",
                "NativeViewStepperApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewStepperWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
