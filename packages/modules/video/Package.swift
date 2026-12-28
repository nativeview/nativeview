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
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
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
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../media-fit/cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AVFoundation", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AVKit", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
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
    ],
    swiftLanguageModes: [.v6]
)
