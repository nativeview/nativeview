// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail fast with the fix on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "cxx/include/nv/widgets/WidgetsHybridAbi.generated.h",
    "apple/Sources/NativeViewWidgetsHostApple/WidgetsHybridSpec.generated.swift",
    "apple/Sources/NativeViewWidgetsProviderApple/NvWidgetsTables.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nativeview-xtask -- codegen abi` from the repository root")
}

// Two distinct Apple library products so Main Apps (`NativeViewWidgetsHostApple`) and WidgetKit `.appex`
// extensions (`NativeViewWidgetsProviderApple`) never collide at link time and extensions never pull in
// `libnv_runtime` or `WidgetsHost` control-plane symbols.
let package = Package(
    name: "NativeViewWidgetsApple",
    platforms: [.iOS(.v17), .macOS(.v14), .tvOS(.v17), .watchOS(.v10), .visionOS(.v2)],
    products: [
        .library(name: "NativeViewWidgetsSharedApple", targets: ["NativeViewWidgetsSharedApple"]),
        .library(name: "NativeViewWidgetsHostApple", targets: ["NativeViewWidgetsHostApple"]),
        .library(name: "NativeViewWidgetsProviderApple", targets: ["NativeViewWidgetsProviderApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../adaptive-paint"),
        .package(path: "../glass"),
        .package(path: "../linking"),
        .package(path: "../media-fit"),
        .package(path: "../image"),
        .package(path: "../svg"),
        .package(path: "../gauge"),
        .package(path: "../progress"),
        .package(path: "../date-text"),
        .package(path: "../toggle"),
    ],
    targets: [
        .target(
            name: "WidgetsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/WidgetsHybridAbi"
        ),
        .target(
            name: "CNvWidgetsScene",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/CNvWidgetsScene"
        ),
        .target(
            name: "NativeViewWidgetsSharedApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWidgetsSharedApple"
        ),
        .target(
            name: "NativeViewWidgetsHostApple",
            dependencies: [
                "NativeViewWidgetsSharedApple",
                "WidgetsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWidgetsHostApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewWidgetsProviderApple",
            dependencies: [
                "NativeViewWidgetsSharedApple",
                "CNvWidgetsScene",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "NativeViewAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NativeViewGlassApple", package: "glass"),
                .product(name: "NativeViewLinkingTables", package: "linking"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewImageApple", package: "image"),
                .product(name: "NativeViewSvgApple", package: "svg"),
                .product(name: "NativeViewGaugeApple", package: "gauge"),
                .product(name: "NativeViewProgressApple", package: "progress"),
                .product(name: "NativeViewDateTextApple", package: "date-text"),
                .product(name: "NativeViewToggleApple", package: "toggle"),
            ],
            path: "apple/Sources/NativeViewWidgetsProviderApple"
        ),
        .testTarget(
            name: "NativeViewWidgetsAppleTests",
            dependencies: [
                "NativeViewWidgetsSharedApple",
                "NativeViewWidgetsHostApple",
                "NativeViewWidgetsProviderApple",
                "WidgetsHybridAbi",
                "CNvWidgetsScene",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
                .product(name: "NativeViewAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NativeViewGlassApple", package: "glass"),
                .product(name: "NativeViewLinkingTables", package: "linking"),
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewImageApple", package: "image"),
                .product(name: "NativeViewSvgApple", package: "svg"),
                .product(name: "NativeViewGaugeApple", package: "gauge"),
                .product(name: "NativeViewProgressApple", package: "progress"),
                .product(name: "NativeViewDateTextApple", package: "date-text"),
                .product(name: "NativeViewToggleApple", package: "toggle"),
            ],
            path: "apple/Tests/NativeViewWidgetsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
