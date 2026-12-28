// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewNetworkApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewNetworkApple", targets: ["NativeViewNetworkApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NetworkHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NetworkHybridAbi"
        ),
        .target(
            name: "NativeViewNetworkApple",
            dependencies: [
                "NetworkHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewNetworkApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
