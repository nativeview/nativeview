// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings and contract vectors are gitignored: fail with the fix instead of
// "cannot find '…' in scope" on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NativeViewLinkingTables/NvLinkingTables.generated.swift",
    "apple/Sources/NativeViewLinkingApple/LinkingHybridSpec.generated.swift",
    "apple/Tests/NativeViewLinkingAppleTests/LinkingContractVectors.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nativeview-xtask -- codegen abi` from the repository root")
}

let package = Package(
    name: "NativeViewLinkingApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewLinkingTables", targets: ["NativeViewLinkingTables"]),
        .library(name: "NativeViewLinkingApple", targets: ["NativeViewLinkingApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewLinkingTables",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewLinkingTables"
        ),
        .target(
            name: "LinkingHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/LinkingHybridAbi"
        ),
        .target(
            name: "NativeViewLinkingAppleCore",
            path: "apple/Sources/NativeViewLinkingAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
                .linkedFramework("StoreKit", .when(platforms: [.iOS])),
            ]
        ),
        .target(
            name: "NativeViewLinkingApple",
            dependencies: [
                "NativeViewLinkingTables",
                "LinkingHybridAbi",
                "NativeViewLinkingAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewLinkingApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewLinkingAppleTests",
            dependencies: [
                "NativeViewLinkingApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewLinkingAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
