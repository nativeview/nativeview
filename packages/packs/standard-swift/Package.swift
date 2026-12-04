// swift-tools-version: 5.9
import PackageDescription

let osModules = [
    "clipboard", "filesystem", "secure-store", "linking", "system-env",
    "haptics", "desktop-menu", "webview", "camera", "video", "app-scene",
]
let visualModules = ["media-fit", "svg", "canvas", "image", "toggle", "gauge", "progress", "date-text", "charts", "text-input"]

let sharedTargetDeps: [Target.Dependency] = [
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
    .product(name: "NveSvgSwiftUI", package: "svg"),
    .product(name: "NveCanvasSwiftUI", package: "canvas"),
    .product(name: "NveImageSwiftUI", package: "image"),
    .product(name: "NveToggleSwiftUI", package: "toggle"),
    .product(name: "NveGaugeSwiftUI", package: "gauge"),
    .product(name: "NveProgressSwiftUI", package: "progress"),
    .product(name: "NveDateTextSwiftUI", package: "date-text"),
    .product(name: "NveChartsSwiftUI", package: "charts"),
    .product(name: "NveTextInputSwiftUI", package: "text-input"),
]

let testOnlyVisualAppleDeps: [Target.Dependency] = [
    "NveStandardSwift",
    .product(name: "NveSwiftUITestSupport", package: "swift"),
    .product(name: "NveMediaFit", package: "media-fit"),
    .product(name: "NveSvgApple", package: "svg"),
    .product(name: "NveCanvasApple", package: "canvas"),
    .product(name: "NveImageApple", package: "image"),
    .product(name: "NveToggleApple", package: "toggle"),
    .product(name: "NveGaugeApple", package: "gauge"),
    .product(name: "NveProgressApple", package: "progress"),
    .product(name: "NveDateTextApple", package: "date-text"),
    .product(name: "NveChartsApple", package: "charts"),
    .product(name: "NveTextInputApple", package: "text-input"),
]

let package = Package(
    name: "NveStandardSwift",
    platforms: [.iOS(.v16), .macOS(.v13), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NveStandardSwift", targets: ["NveStandardSwift"])],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") },
    targets: [
        .target(name: "NveStandardSwift", dependencies: sharedTargetDeps, path: "Sources/NveStandardSwift"),
        .testTarget(
            name: "NveStandardSwiftTests",
            dependencies: testOnlyVisualAppleDeps + sharedTargetDeps,
            path: "Tests/NveStandardSwiftTests"
        ),
    ]
)
