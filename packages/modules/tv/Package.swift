// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewTv",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewTvDirect", targets: ["NativeViewTvDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "TvHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/TvHybridAbi"
        ),
        .target(
            name: "NativeViewTvDirect",
            dependencies: [
                "TvHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewTvDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewTvTests",
            dependencies: [
                "NativeViewTvDirect",
                "TvHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewTvTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
