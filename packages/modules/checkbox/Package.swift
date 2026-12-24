// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCheckboxApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewCheckboxApple", targets: ["NativeViewCheckboxApple"]),
        .library(name: "NativeViewCheckboxWatchOS", targets: ["NativeViewCheckboxWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewCheckboxApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCheckboxApple"
        ),
        .target(
            name: "NativeViewCheckboxWatchOS",
            dependencies: [
                "NativeViewCheckboxApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewCheckboxWatchOS"
        ),
        .testTarget(
            name: "NativeViewCheckboxAppleTests",
            dependencies: [
                "NativeViewCheckboxApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewCheckboxAppleTests"
        ),
        .testTarget(
            name: "NativeViewCheckboxWatchOSTests",
            dependencies: [
                "NativeViewCheckboxWatchOS",
                "NativeViewCheckboxApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewCheckboxWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
