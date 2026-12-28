// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewAssetsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAssetsAppleCore", targets: ["NativeViewAssetsAppleCore"]),
        .library(name: "NativeViewAssetsDirect", targets: ["NativeViewAssetsDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewAssetsAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAssetsAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
            ]
        ),
        .target(
            name: "AssetsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/AssetsHybridAbi"
        ),
        .target(
            name: "NativeViewAssetsDirect",
            dependencies: [
                "AssetsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAssetsDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewAssetsAppleTests",
            dependencies: [
                "NativeViewAssetsAppleCore",
                "NativeViewAssetsDirect",
                "AssetsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewAssetsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
