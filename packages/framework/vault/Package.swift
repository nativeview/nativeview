// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewVault",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewVaultDirect", targets: ["NativeViewVaultDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "VaultHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/VaultHybridAbi"
        ),
        .target(
            name: "NativeViewVaultDirect",
            dependencies: [
                "VaultHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewVaultDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewVaultTests",
            dependencies: [
                "NativeViewVaultDirect",
                "VaultHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewVaultTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
