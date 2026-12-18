// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewStorageApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewStorageApple", targets: ["NativeViewStorageApple"]),
        .library(name: "NativeViewStorageDirect", targets: ["NativeViewStorageDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "StorageHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/StorageHybridAbi"
        ),
        .target(
            name: "NativeViewStorageApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewStorageApple"
        ),
        .target(
            name: "NativeViewStorageDirect",
            dependencies: [
                "StorageHybridAbi",
                "NativeViewStorageApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewStorageDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewStorageAppleTests",
            dependencies: [
                "NativeViewStorageApple",
                "NativeViewStorageDirect",
                "StorageHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewStorageAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
