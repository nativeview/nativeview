// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMdx",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMdxDirect", targets: ["NativeViewMdxDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "MdxHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/MdxHybridAbi"
        ),
        .target(
            name: "NativeViewMdxDirect",
            dependencies: [
                "MdxHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewMdxDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewMdxTests",
            dependencies: [
                "NativeViewMdxDirect",
                "MdxHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewMdxTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
