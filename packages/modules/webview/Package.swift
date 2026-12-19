// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Generated Direct-FFI bindings are gitignored: fail with the fix instead of
// "cannot find '…' in scope" on a fresh clone.
let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
for generated in [
    "apple/Sources/NativeViewWebViewApple/WebviewHybridSpec.generated.swift",
    "apple/Sources/NativeViewWebViewApple/NvWebviewTables.generated.swift",
    "cxx/include/nv/webview/nv_webview_policy.generated.h",
] where !FileManager.default.fileExists(atPath: packageDir.appendingPathComponent(generated).path) {
    fatalError("\(generated) is missing: run `cargo run --locked -p nativeview-cli -- codegen abi` from the repository root")
}

let package = Package(
    name: "NativeViewWebViewApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "WebviewHybridAbi", targets: ["WebviewHybridAbi"]),
        .library(name: "NativeViewWebViewAppleCore", targets: ["NativeViewWebViewAppleCore"]),
        .library(name: "NativeViewWebViewApple", targets: ["NativeViewWebViewApple"]),
        .library(name: "NativeViewWebViewSwiftUI", targets: ["NativeViewWebViewSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "WebviewHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/WebViewHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NativeViewWebViewAppleCore",
            path: "apple/Sources/NativeViewWebViewAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
                .linkedFramework("WebKit", .when(platforms: [.macOS, .iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewWebViewApple",
            dependencies: [
                "WebviewHybridAbi",
                "NativeViewWebViewAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWebViewApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewWebViewSwiftUI",
            dependencies: [
                "NativeViewWebViewApple",
                "NativeViewWebViewAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewWebViewSwiftUI"
        ),
        .testTarget(
            name: "NativeViewWebViewAppleTests",
            dependencies: [
                "NativeViewWebViewApple",
                "WebviewHybridAbi",
                "NativeViewWebViewAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewWebViewAppleTests"
        ),
        .testTarget(
            name: "NativeViewWebViewSwiftUITests",
            dependencies: [
                "NativeViewWebViewSwiftUI",
                "NativeViewWebViewApple",
                "NativeViewWebViewAppleCore",
                "WebviewHybridAbi",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewWebViewSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
