// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveSwiftUI",
    platforms: [
        .iOS(.v16),
        .macOS(.v13),
        .tvOS(.v16),
        .watchOS(.v9),
        .visionOS(.v1),
    ],
    products: [
        .library(
            name: "NveSwiftUI",
            targets: ["NveSwiftUI"]
        ),
    ],
    dependencies: [
        // Static host runtime + the generated C ABI (`nve codegen abi`), shared by every Apple host.
        .package(path: "../../packages/core/host-swift"),
        // Shared Apple ARC Objective-C cores (image cache/decoder, CoreText typography, text input hints).
        .package(path: "../apple-common"),
        .package(path: "../../packages/modules/clipboard"),
        .package(path: "../../packages/modules/filesystem"),
        .package(path: "../../packages/modules/secure-store"),
        .package(path: "../../packages/modules/linking"),
        .package(path: "../../packages/modules/system-env"),
        .package(path: "../../packages/modules/haptics"),
        // Native Apple desktop-menu Direct-FFI leaf (`NSMenu` / `NSStatusItem` on macOS, honest all-false elsewhere).
        .package(path: "../../packages/modules/desktop-menu"),
        // Canonical Apple native view cores (`NSVisualEffectView`/`UIVisualEffectView`, `WKWebView`, `AVPlayerLayer`).
        .package(path: "../../packages/modules/blur"),
        .package(path: "../../packages/modules/webview"),
        .package(path: "../../packages/modules/video"),
    ],
    targets: [
        .target(
            name: "NveSwiftUI",
            dependencies: [
                .product(name: "NveAppleCore", package: "apple-common"),
                .product(name: "NveBlurAppleCore", package: "blur"),
                .product(name: "NveWebViewAppleCore", package: "webview"),
                .product(name: "NveVideoAppleCore", package: "video"),
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
                .product(name: "NveClipboardApple", package: "clipboard"),
                .product(name: "NveFilesystemApple", package: "filesystem"),
                .product(name: "NveSecureStoreApple", package: "secure-store"),
                .product(name: "NveLinkingApple", package: "linking"),
                .product(name: "NveSystemEnvApple", package: "system-env"),
                .product(name: "NveHapticsApple", package: "haptics"),
                .product(name: "DesktopMenuHybridAbi", package: "desktop-menu"),
                .product(name: "NveDesktopMenuApple", package: "desktop-menu"),
            ],
            path: "Sources/NveSwiftUI"
        ),
        .testTarget(
            name: "NveSwiftUITests",
            dependencies: [
                "NveSwiftUI",
                .product(name: "NveBlurAppleCore", package: "blur"),
                .product(name: "NveWebViewAppleCore", package: "webview"),
                .product(name: "NveVideoAppleCore", package: "video"),
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
                .product(name: "NveClipboardApple", package: "clipboard"),
                .product(name: "NveFilesystemApple", package: "filesystem"),
                .product(name: "NveSecureStoreApple", package: "secure-store"),
                .product(name: "NveLinkingApple", package: "linking"),
                .product(name: "NveSystemEnvApple", package: "system-env"),
                .product(name: "NveHapticsApple", package: "haptics"),
                .product(name: "DesktopMenuHybridAbi", package: "desktop-menu"),
                .product(name: "NveDesktopMenuApple", package: "desktop-menu"),
            ],
            path: "Tests/NveSwiftUITests"
        ),
    ]
)
