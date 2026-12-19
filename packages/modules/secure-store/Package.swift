// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSecureStoreApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSecureStoreApple", targets: ["NativeViewSecureStoreApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SecureStoreHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SecureStoreHybridAbi"
        ),
        .target(
            name: "NativeViewSecureStoreAppleCore",
            path: "apple/Sources/NativeViewSecureStoreAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
            ]
        ),
        .target(
            name: "NativeViewSecureStoreApple",
            dependencies: [
                "SecureStoreHybridAbi",
                "NativeViewSecureStoreAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSecureStoreApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewSecureStoreAppleTests",
            dependencies: [
                "NativeViewSecureStoreApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewSecureStoreAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
