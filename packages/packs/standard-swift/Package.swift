// swift-tools-version: 5.9
import PackageDescription

let osModules = [
    "clipboard", "filesystem", "secure-store", "linking", "system-env",
    "haptics", "desktop-menu", "webview", "camera", "video", "app-scene",
]
let visualModules = ["media-fit", "svg", "canvas", "image", "toggle", "gauge", "progress", "date-text", "charts", "text-input"]

let sharedTargetDeps: [Target.Dependency] = [
    .product(name: "NativeViewSwiftUI", package: "swiftui"),
    .product(name: "CNvAbi", package: "host-swift"),
    .product(name: "NativeViewHost", package: "host-swift"),
    .product(name: "NativeViewHostAbi", package: "host-swift"),
    .product(name: "NativeViewClipboardApple", package: "clipboard"),
    .product(name: "NativeViewFilesystemApple", package: "filesystem"),
    .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
    .product(name: "NativeViewLinkingApple", package: "linking"),
    .product(name: "NativeViewSystemEnvApple", package: "system-env"),
    .product(name: "NativeViewHapticsApple", package: "haptics"),
    .product(name: "DesktopMenuHybridAbi", package: "desktop-menu"),
    .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
    .product(name: "WebviewHybridAbi", package: "webview"),
    .product(name: "NativeViewWebViewApple", package: "webview"),
    .product(name: "CameraHybridAbi", package: "camera"),
    .product(name: "NativeViewCameraApple", package: "camera"),
    .product(name: "VideoHybridAbi", package: "video"),
    .product(name: "NativeViewVideoApple", package: "video"),
    .product(name: "AppSceneHybridAbi", package: "app-scene"),
    .product(name: "NativeViewAppSceneApple", package: "app-scene"),
    .product(name: "NativeViewSvgSwiftUI", package: "svg"),
    .product(name: "NativeViewCanvasSwiftUI", package: "canvas"),
    .product(name: "NativeViewImageSwiftUI", package: "image"),
    .product(name: "NativeViewToggleSwiftUI", package: "toggle"),
    .product(name: "NativeViewGaugeSwiftUI", package: "gauge"),
    .product(name: "NativeViewProgressSwiftUI", package: "progress"),
    .product(name: "NativeViewDateTextSwiftUI", package: "date-text"),
    .product(name: "NativeViewChartsSwiftUI", package: "charts"),
    .product(name: "NativeViewTextInputSwiftUI", package: "text-input"),
]

let testOnlyVisualAppleDeps: [Target.Dependency] = [
    "NativeViewStandardSwift",
    .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
    .product(name: "NativeViewMediaFit", package: "media-fit"),
    .product(name: "NativeViewSvgApple", package: "svg"),
    .product(name: "NativeViewCanvasApple", package: "canvas"),
    .product(name: "NativeViewImageApple", package: "image"),
    .product(name: "NativeViewToggleApple", package: "toggle"),
    .product(name: "NativeViewGaugeApple", package: "gauge"),
    .product(name: "NativeViewProgressApple", package: "progress"),
    .product(name: "NativeViewDateTextApple", package: "date-text"),
    .product(name: "NativeViewChartsApple", package: "charts"),
    .product(name: "NativeViewTextInputApple", package: "text-input"),
]

let package = Package(
    name: "NativeViewStandardSwift",
    platforms: [.iOS(.v16), .macOS(.v13), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NativeViewStandardSwift", targets: ["NativeViewStandardSwift"])],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") },
    targets: [
        .target(name: "NativeViewStandardSwift", dependencies: sharedTargetDeps, path: "Sources/NativeViewStandardSwift"),
        .testTarget(
            name: "NativeViewStandardSwiftTests",
            dependencies: testOnlyVisualAppleDeps + sharedTargetDeps,
            path: "Tests/NativeViewStandardSwiftTests"
        ),
    ]
)
