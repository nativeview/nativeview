// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail with the exact fix on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NveVideoApple/VideoHybridSpec.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nve-cli -- codegen abi` from the repository root")
}

let package = Package(
    name: "NveVideoApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "VideoHybridAbi", targets: ["VideoHybridAbi"]),
        .library(name: "NveVideoAppleCore", targets: ["NveVideoAppleCore"]),
        .library(name: "NveVideoApple", targets: ["NveVideoApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "VideoHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/VideoHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NveVideoAppleCore",
            path: "apple/Sources/NveVideoAppleCore",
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
            name: "NveVideoApple",
            dependencies: [
                "VideoHybridAbi",
                "NveVideoAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveVideoApple"
        ),
        .testTarget(
            name: "NveVideoAppleTests",
            dependencies: [
                "NveVideoApple",
                "VideoHybridAbi",
                "NveVideoAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NveVideoAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
