// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ImageShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "ImageShowcaseApp", targets: ["ImageShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../media-fit"),
        .package(path: "../../../../backends/watchos"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/test-support/swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewImageWatchOS", package: "image"),
                .product(name: "NativeViewImageApple", package: "image"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "ImageShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/ImageShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewImageWatchOS", package: "image"),
                .product(name: "NativeViewImageApple", package: "image"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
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
