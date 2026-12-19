// swift-tools-version:6.0
import PackageDescription

// Native Apple leaf for `nativeview-desktop-menu` (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`):
// Swift 6 strict concurrency wrapping the single canonical ARC Objective-C `NativeViewDesktopMenuAppleCore`
// (`NSMenu` / `NSStatusItem` on macOS; honest all-false capability reporting on non-macOS Apple OSes).
let package = Package(
    name: "NativeViewDesktopMenuApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "DesktopMenuHybridAbi", targets: ["DesktopMenuHybridAbi"]),
        .library(name: "NativeViewDesktopMenuApple", targets: ["NativeViewDesktopMenuApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "DesktopMenuHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/DesktopMenuHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NativeViewDesktopMenuAppleCore",
            dependencies: [
                "DesktopMenuHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDesktopMenuAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
            ]
        ),
        .target(
            name: "NativeViewDesktopMenuApple",
            dependencies: [
                "DesktopMenuHybridAbi",
                "NativeViewDesktopMenuAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewDesktopMenuApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewDesktopMenuAppleTests",
            dependencies: [
                "NativeViewDesktopMenuApple",
                "DesktopMenuHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewDesktopMenuAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
