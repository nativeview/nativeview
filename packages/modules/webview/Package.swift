// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail with the fix instead of
// "cannot find '…' in scope" on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NveWebViewApple/WebviewHybridSpec.generated.swift",
    "cxx/include/nve/webview/nve_webview_policy.generated.h",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nve-cli -- codegen abi` from the repository root")
}

let package = Package(
    name: "NveWebViewApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "WebviewHybridAbi", targets: ["WebviewHybridAbi"]),
        .library(name: "NveWebViewAppleCore", targets: ["NveWebViewAppleCore"]),
        .library(name: "NveWebViewApple", targets: ["NveWebViewApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "WebviewHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/WebViewHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NveWebViewAppleCore",
            path: "apple/Sources/NveWebViewAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
                .linkedFramework("WebKit", .when(platforms: [.macOS, .iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NveWebViewApple",
            dependencies: [
                "WebviewHybridAbi",
                "NveWebViewAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveWebViewApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
