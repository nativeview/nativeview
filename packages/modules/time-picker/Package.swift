// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewTimePickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewTimePickerApple", targets: ["NativeViewTimePickerApple"]),
        .library(name: "NativeViewTimePickerWatchOS", targets: ["NativeViewTimePickerWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewTimePickerApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewTimePickerApple"
        ),
        .target(
            name: "NativeViewTimePickerWatchOS",
            dependencies: [
                "NativeViewTimePickerApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewTimePickerWatchOS"
        ),
        .testTarget(
            name: "NativeViewTimePickerAppleTests",
            dependencies: [
                "NativeViewTimePickerApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewTimePickerAppleTests"
        ),
        .testTarget(
            name: "NativeViewTimePickerWatchOSTests",
            dependencies: [
                "NativeViewTimePickerWatchOS",
                "NativeViewTimePickerApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewTimePickerWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
