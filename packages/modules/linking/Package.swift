// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings and contract vectors are gitignored: fail with the fix instead of
// "cannot find '…' in scope" on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NveLinkingApple/LinkingHybridSpec.generated.swift",
    "apple/Tests/NveLinkingAppleTests/LinkingContractVectors.generated.swift",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nve-cli -- codegen abi` from the repository root")
}

let package = Package(
    name: "NveLinkingApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveLinkingApple", targets: ["NveLinkingApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "LinkingHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/LinkingHybridAbi"
        ),
        .target(
            name: "NveLinkingAppleCore",
            path: "apple/Sources/NveLinkingAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NveLinkingApple",
            dependencies: [
                "LinkingHybridAbi",
                "NveLinkingAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveLinkingApple"
        ),
        .testTarget(
            name: "NveLinkingAppleTests",
            dependencies: [
                "NveLinkingApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/Tests/NveLinkingAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
