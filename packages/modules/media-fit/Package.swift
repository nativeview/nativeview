// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMediaFit",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMediaFit", targets: ["NativeViewMediaFit"]),
        .library(name: "NativeViewMediaFitDirect", targets: ["NativeViewMediaFitDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "MediaFitHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/MediaFitHybridAbi"
        ),
        .target(
            name: "NativeViewMediaFit",
            path: "apple/Sources/NativeViewMediaFit"
        ),
        .target(
            name: "NativeViewMediaFitDirect",
            dependencies: [
                "MediaFitHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewMediaFitDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewMediaFitTests",
            dependencies: [
                "NativeViewMediaFit",
                "NativeViewMediaFitDirect",
                "MediaFitHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewMediaFitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
