// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewBiometricsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewBiometricsApple", targets: ["NativeViewBiometricsApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "BiometricsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/BiometricsHybridAbi"
        ),
        .target(
            name: "NativeViewBiometricsApple",
            dependencies: [
                "BiometricsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewBiometricsApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
