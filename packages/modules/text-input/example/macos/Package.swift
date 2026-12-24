// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TextInputShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "TextInputShowcaseApp", targets: ["TextInputShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/watchos"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewTextInputWatchOS", package: "text-input"),
                .product(name: "NativeViewTextInputApple", package: "text-input"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "TextInputShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/TextInputShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewTextInputWatchOS", package: "text-input"),
                .product(name: "NativeViewTextInputApple", package: "text-input"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
