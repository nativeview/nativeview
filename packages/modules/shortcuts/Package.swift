// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewShortcuts",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewShortcutsDirect", targets: ["NativeViewShortcutsDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShortcutsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/ShortcutsHybridAbi"
        ),
        .target(
            name: "NativeViewShortcutsDirect",
            dependencies: [
                "ShortcutsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewShortcutsDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewShortcutsTests",
            dependencies: [
                "NativeViewShortcutsDirect",
                "ShortcutsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewShortcutsTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
