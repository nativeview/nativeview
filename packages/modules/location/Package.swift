// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewLocationApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewLocationApple", targets: ["NativeViewLocationApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "LocationHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/LocationHybridAbi"
        ),
        .target(
            name: "NativeViewLocationApple",
            dependencies: [
                "LocationHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewLocationApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
