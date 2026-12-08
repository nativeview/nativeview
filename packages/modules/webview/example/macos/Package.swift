// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "WebViewShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "WebViewShowcaseApp", targets: ["WebViewShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewWebViewApple", package: "webview"),
                .product(name: "NativeViewWebViewAppleCore", package: "webview"),
                .product(name: "NativeViewWebViewSwiftUI", package: "webview"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "WebViewShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewWebViewApple", package: "webview"),
            ],
            path: "Sources/App"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewWebViewApple", package: "webview"),
                .product(name: "NativeViewWebViewAppleCore", package: "webview"),
                .product(name: "NativeViewWebViewSwiftUI", package: "webview"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
