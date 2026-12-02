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
        // Native Apple WebView Direct-FFI leaf (`WKWebView` on macOS/iOS/visionOS, honest all-false on tvOS/watchOS).
        .package(path: "../../packages/modules/webview"),
        // Canonical Apple AVFoundation camera Direct-FFI core (`NveCameraAppleCore` + `NveCameraApple`).
        .package(path: "../../packages/modules/camera"),
        // Native Apple Video Direct-FFI leaf (`AVFoundation` on macOS/iOS/tvOS/visionOS, honest all-false on watchOS).
        .package(path: "../../packages/modules/video"),
        // Native Apple app-scene Direct-FFI leaf (`NSApp` presence, dock badge, displays, `NSPanel`/`NSPopover` flyout).
        .package(path: "../../packages/modules/app-scene"),
    ],
    targets: [
        .target(
            name: "NveSwiftUI",
            dependencies: [
                .product(name: "NveAppleCore", package: "apple-common"),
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
                .product(name: "WebviewHybridAbi", package: "webview"),
                .product(name: "NveWebViewApple", package: "webview"),
                .product(name: "CameraHybridAbi", package: "camera"),
                .product(name: "NveCameraApple", package: "camera"),
                .product(name: "VideoHybridAbi", package: "video"),
                .product(name: "NveVideoApple", package: "video"),
                .product(name: "AppSceneHybridAbi", package: "app-scene"),
                .product(name: "NveAppSceneApple", package: "app-scene"),
            ],
            path: "Sources/NveSwiftUI"
        ),
        .testTarget(
            name: "NveSwiftUITests",
            dependencies: [
                "NveSwiftUI",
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
                .product(name: "WebviewHybridAbi", package: "webview"),
                .product(name: "NveWebViewApple", package: "webview"),
                .product(name: "CameraHybridAbi", package: "camera"),
                .product(name: "NveCameraApple", package: "camera"),
                .product(name: "VideoHybridAbi", package: "video"),
                .product(name: "NveVideoApple", package: "video"),
                .product(name: "AppSceneHybridAbi", package: "app-scene"),
                .product(name: "NveAppSceneApple", package: "app-scene"),
            ],
            path: "Tests/NveSwiftUITests"
        ),
    ]
)
