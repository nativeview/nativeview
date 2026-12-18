// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "WebViewSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "WebViewSwiftExample",
            dependencies: [
                .product(name: "NativeViewWebViewApple", package: "webview"),
            ]
        ),
    ]
)
