// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveStandardSwift",
    platforms: [
        .iOS(.v16),
        .macOS(.v13),
        .tvOS(.v16),
        .watchOS(.v9),
        .visionOS(.v1),
    ],
    products: [
        .library(
            name: "NveStandardSwift",
            targets: ["NveStandardSwift"]
        ),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../modules/clipboard"),
        .package(path: "../../modules/filesystem"),
        .package(path: "../../modules/secure-store"),
        .package(path: "../../modules/linking"),
        .package(path: "../../modules/system-env"),
        .package(path: "../../modules/haptics"),
        .package(path: "../../modules/desktop-menu"),
        .package(path: "../../modules/webview"),
        .package(path: "../../modules/camera"),
        .package(path: "../../modules/video"),
        .package(path: "../../modules/app-scene"),
    ],
    targets: [
        .target(
            name: "NveStandardSwift",
            dependencies: [
                .product(name: "NveSwiftUI", package: "swiftui"),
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
            path: "Sources/NveStandardSwift"
        ),
        .testTarget(
            name: "NveStandardSwiftTests",
            dependencies: [
                "NveStandardSwift",
                .product(name: "NveSwiftUI", package: "swiftui"),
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
            path: "Tests/NveStandardSwiftTests"
        ),
    ]
)
