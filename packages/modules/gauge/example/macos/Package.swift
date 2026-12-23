// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GaugeShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "GaugeShowcaseApp", targets: ["GaugeShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/watchos"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewGaugeWatchOS", package: "gauge"),
                .product(name: "NativeViewGaugeApple", package: "gauge"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "GaugeShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/GaugeShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewGaugeWatchOS", package: "gauge"),
                .product(name: "NativeViewGaugeApple", package: "gauge"),
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
