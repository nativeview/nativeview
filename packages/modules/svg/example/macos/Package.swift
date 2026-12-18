// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SvgShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "SvgShowcaseApp", targets: ["SvgShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/swiftui"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewSvgSwiftUI", package: "svg"),
                .product(name: "NativeViewSvgApple", package: "svg"),
                .product(name: "NativeViewSvgAppleCore", package: "svg"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "SvgShowcaseApp",
            dependencies: ["ShowcaseKit"],
            path: "Sources/SvgShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewSvgSwiftUI", package: "svg"),
                .product(name: "NativeViewSvgApple", package: "svg"),
                .product(name: "NativeViewSvgAppleCore", package: "svg"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
