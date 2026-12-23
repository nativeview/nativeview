// swift-tools-version: 5.9
import PackageDescription

let osModules = [
    "clipboard", "filesystem", "secure-store", "linking", "system-env",
    "haptics", "notifications", "desktop-menu", "camera", "app-scene",
]
let visualModules = [
    "media-fit", "svg", "image", "canvas", "shader", "toggle", "gauge", "progress", "checkbox", "slider",
    "select", "date-picker", "time-picker", "stepper", "segmented-control", "color-picker",
    "date-text", "charts", "text-input", "button", "glass", "lottie", "particles", "webview", "video", "native-component",
    "context-menu",
]
let watchosVisualProducts: [(String, String)] = [
    ("Svg", "svg"), ("Image", "image"), ("Canvas", "canvas"), ("Shader", "shader"),
    ("Toggle", "toggle"), ("Gauge", "gauge"),
    ("Progress", "progress"), ("Checkbox", "checkbox"), ("Slider", "slider"),
    ("Select", "select"), ("TimePicker", "time-picker"),
    ("Stepper", "stepper"), ("SegmentedControl", "segmented-control"),
    ("DateText", "date-text"), ("Charts", "charts"),
    ("TextInput", "text-input"), ("Button", "button"), ("Glass", "glass"),
    ("ContextMenu", "context-menu"),
]
let appleOnlyVisualProducts: [(String, String)] = [
    ("DatePicker", "date-picker"), ("ColorPicker", "color-picker"),
    ("Lottie", "lottie"), ("Particles", "particles"),
    ("WebView", "webview"), ("Video", "video"), ("NativeComponent", "native-component"),
]

let sharedTargetDeps: [Target.Dependency] = [
    .product(name: "NativeViewApple", package: "apple"),
    .product(name: "NativeViewWatchOS", package: "watchos"),
    .product(name: "CNvAbi", package: "host-swift"),
    .product(name: "NativeViewHost", package: "host-swift"),
    .product(name: "NativeViewHostAbi", package: "host-swift"),
    .product(name: "NativeViewClipboardApple", package: "clipboard"),
    .product(name: "NativeViewFilesystemApple", package: "filesystem"),
    .product(name: "NativeViewSecureStoreApple", package: "secure-store"),
    .product(name: "NativeViewLinkingApple", package: "linking"),
    .product(name: "NativeViewSystemEnvApple", package: "system-env"),
    .product(name: "NativeViewHapticsApple", package: "haptics"),
    .product(name: "NativeViewNotificationsApple", package: "notifications"),
    .product(name: "DesktopMenuHybridAbi", package: "desktop-menu"),
    .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
    .product(name: "CameraHybridAbi", package: "camera"),
    .product(name: "NativeViewCameraApple", package: "camera"),
    .product(name: "AppSceneHybridAbi", package: "app-scene"),
    .product(name: "NativeViewAppSceneApple", package: "app-scene"),
] + watchosVisualProducts.map { .product(name: "NativeView\($0.0)WatchOS", package: $0.1) }

let testOnlyVisualAppleDeps: [Target.Dependency] = [
    "NativeViewStandardSwift",
    .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
    .product(name: "NativeViewMediaFit", package: "media-fit"),
    .product(name: "NativeViewWebViewAppleCore", package: "webview"),
    .product(name: "WebviewHybridAbi", package: "webview"),
    .product(name: "NativeViewVideoAppleCore", package: "video"),
    .product(name: "VideoHybridAbi", package: "video"),
] + (watchosVisualProducts + appleOnlyVisualProducts).map { .product(name: "NativeView\($0.0)Apple", package: $0.1) }

let package = Package(
    name: "NativeViewStandardSwift",
    platforms: [.iOS(.v16), .macOS(.v13), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NativeViewStandardSwift", targets: ["NativeViewStandardSwift"])],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/apple"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") },
    targets: [
        .target(name: "NativeViewStandardSwift", dependencies: sharedTargetDeps, path: "Sources/NativeViewStandardSwift"),
        .testTarget(name: "NativeViewStandardSwiftTests", dependencies: testOnlyVisualAppleDeps + sharedTargetDeps, path: "Tests/NativeViewStandardSwiftTests"),
    ]
)
