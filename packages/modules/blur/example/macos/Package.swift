// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "BlurShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseUI", targets: ["ShowcaseUI"]),
        .executable(name: "BlurShowcaseApp", targets: ["ShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../backends/swiftui"),
        .package(path: "../../../../core/host-swift"),
        .package(path: "../../../../tools/showcase-kit/apple-ui"),
    ],
    targets: [
        .target(
            name: "ShowcaseUI",
            dependencies: [
                .product(name: "NativeViewShowcase", package: "apple-ui"),
                .product(name: "NativeViewBlurSwiftUI", package: "blur"),
                .product(name: "NativeViewBlurApple", package: "blur"),
                .product(name: "NativeViewBlurAppleCore", package: "blur"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseUI"
        ),
        .executableTarget(
            name: "ShowcaseApp",
            dependencies: ["ShowcaseUI"],
            path: "Sources/ShowcaseApp"
        ),
        .testTarget(
            name: "ShowcaseTests",
            dependencies: [
                "ShowcaseUI",
                .product(name: "NativeViewBlurSwiftUI", package: "blur"),
                .product(name: "NativeViewBlurApple", package: "blur"),
                .product(name: "NativeViewBlurAppleCore", package: "blur"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Tests/ShowcaseTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
