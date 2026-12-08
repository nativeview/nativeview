// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewStorageApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewStorageApple", targets: ["NativeViewStorageApple"]),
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
                "StorageHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewStorageApple"
        ),
        .testTarget(
            name: "NativeViewStorageAppleTests",
            dependencies: [
                "NativeViewStorageApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewStorageAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
