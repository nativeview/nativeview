// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail fast with the fix on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "cxx/include/nve/widgets/WidgetsHybridAbi.generated.h",
    "apple/Sources/NveWidgetsHostApple/WidgetsHybridSpec.generated.swift",
    "apple/Sources/NveWidgetsProviderApple/NveWidgetsTables.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nve-cli -- codegen abi` from the repository root")
}

// Two distinct Apple library products so Main Apps (`NveWidgetsHostApple`) and WidgetKit `.appex`
// extensions (`NveWidgetsProviderApple`) never collide at link time and extensions never pull in
// `libnve_runtime` or `WidgetsHost` control-plane symbols.
let package = Package(
    name: "NveWidgetsApple",
    platforms: [.iOS(.v17), .macOS(.v14), .watchOS(.v10), .visionOS(.v2)],
    products: [
        .library(name: "NveWidgetsHostApple", targets: ["NveWidgetsHostApple"]),
        .library(name: "NveWidgetsProviderApple", targets: ["NveWidgetsProviderApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../adaptive-paint"),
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
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/WidgetsHybridAbi"
        ),
        .target(
            name: "CNveWidgetsScene",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/CNveWidgetsScene"
        ),
        .target(
            name: "NveWidgetsHostApple",
            dependencies: [
                "WidgetsHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveWidgetsHostApple"
        ),
        .target(
            name: "NveWidgetsProviderApple",
            dependencies: [
                "CNveWidgetsScene",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NveMediaFit", package: "media-fit"),
                .product(name: "NveImageApple", package: "image"),
                .product(name: "NveSvgApple", package: "svg"),
                .product(name: "NveGaugeApple", package: "gauge"),
                .product(name: "NveProgressApple", package: "progress"),
                .product(name: "NveDateTextApple", package: "date-text"),
                .product(name: "NveToggleApple", package: "toggle"),
            ],
            path: "apple/Sources/NveWidgetsProviderApple"
        ),
        .testTarget(
            name: "NveWidgetsAppleTests",
            dependencies: [
                "NveWidgetsHostApple",
                "NveWidgetsProviderApple",
                "CNveWidgetsScene",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveAdaptivePaintApple", package: "adaptive-paint"),
                .product(name: "NveMediaFit", package: "media-fit"),
                .product(name: "NveImageApple", package: "image"),
                .product(name: "NveSvgApple", package: "svg"),
                .product(name: "NveGaugeApple", package: "gauge"),
                .product(name: "NveProgressApple", package: "progress"),
                .product(name: "NveDateTextApple", package: "date-text"),
                .product(name: "NveToggleApple", package: "toggle"),
            ],
            path: "apple/Tests/NveWidgetsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
