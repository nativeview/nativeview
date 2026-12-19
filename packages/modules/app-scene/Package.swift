// swift-tools-version:6.0
import PackageDescription

// Native Apple leaf for `nativeview-app-scene` (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`):
// Swift 6 strict concurrency wrapping the single canonical ARC Objective-C `NativeViewAppSceneAppleCore`
// (`NSApp.activationPolicy`, `dockTile.badgeLabel`, `NSScreen`, `NSPanel`/`NSPopover` on macOS).
let package = Package(
    name: "NativeViewAppSceneApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "AppSceneHybridAbi", targets: ["AppSceneHybridAbi"]),
        .library(name: "NativeViewAppSceneApple", targets: ["NativeViewAppSceneApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "AppSceneHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/AppSceneHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NativeViewAppSceneAppleCore",
            path: "apple/Sources/NativeViewAppSceneAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS])),
            ]
        ),
        .target(
            name: "NativeViewAppSceneApple",
            dependencies: [
                "AppSceneHybridAbi",
                "NativeViewAppSceneAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAppSceneApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewAppSceneAppleTests",
            dependencies: [
                "NativeViewAppSceneApple",
                "AppSceneHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewAppSceneAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
