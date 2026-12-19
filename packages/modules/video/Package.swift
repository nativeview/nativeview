// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail with the exact fix on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NativeViewVideoApple/VideoHybridSpec.generated.swift",
    "apple/Sources/NativeViewVideoApple/NvVideoTables.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nativeview-cli -- codegen abi` from the repository root")
}

let package = Package(
    name: "NativeViewVideoApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "VideoHybridAbi", targets: ["VideoHybridAbi"]),
        .library(name: "NativeViewVideoAppleCore", targets: ["NativeViewVideoAppleCore"]),
        .library(name: "NativeViewVideoApple", targets: ["NativeViewVideoApple"]),
        .library(name: "NativeViewVideoSwiftUI", targets: ["NativeViewVideoSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../media-fit"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "VideoHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/VideoHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NativeViewVideoAppleCore",
            path: "apple/Sources/NativeViewVideoAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AVFoundation", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("CoreMedia", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewVideoApple",
            dependencies: [
                "VideoHybridAbi",
                "NativeViewVideoAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewVideoApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewVideoSwiftUI",
            dependencies: [
                "NativeViewVideoApple",
                "NativeViewVideoAppleCore",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewVideoSwiftUI"
        ),
        .testTarget(
            name: "NativeViewVideoAppleTests",
            dependencies: [
                "NativeViewVideoApple",
                "VideoHybridAbi",
                "NativeViewVideoAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewVideoAppleTests"
        ),
        .testTarget(
            name: "NativeViewVideoSwiftUITests",
            dependencies: [
                "NativeViewVideoSwiftUI",
                "NativeViewVideoApple",
                "NativeViewVideoAppleCore",
                "VideoHybridAbi",
                .product(name: "NativeViewMediaFit", package: "media-fit"),
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewVideoSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
