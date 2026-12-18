// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewClipboardApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewClipboardApple", targets: ["NativeViewClipboardApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ClipboardHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/ClipboardHybridAbi"
        ),
        .target(
            name: "NativeViewClipboardAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewClipboardAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewClipboardApple",
            dependencies: [
                "ClipboardHybridAbi",
                "NativeViewClipboardAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewClipboardApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewClipboardAppleTests",
            dependencies: [
                "NativeViewClipboardApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewClipboardAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
