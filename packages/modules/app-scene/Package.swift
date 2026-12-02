// swift-tools-version:6.0
import PackageDescription

// Native Apple leaf for `nve-app-scene` (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`):
// Swift 6 strict concurrency wrapping the single canonical ARC Objective-C `NveAppSceneAppleCore`
// (`NSApp.activationPolicy`, `dockTile.badgeLabel`, `NSScreen`, `NSPanel`/`NSPopover` on macOS).
let package = Package(
    name: "NveAppSceneApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "AppSceneHybridAbi", targets: ["AppSceneHybridAbi"]),
        .library(name: "NveAppSceneApple", targets: ["NveAppSceneApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "AppSceneHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/AppSceneHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NveAppSceneAppleCore",
            path: "apple/Sources/NveAppSceneAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS])),
            ]
        ),
        .target(
            name: "NveAppSceneApple",
            dependencies: [
                "AppSceneHybridAbi",
                "NveAppSceneAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveAppSceneApple"
        ),
        .testTarget(
            name: "NveAppSceneAppleTests",
            dependencies: [
                "NveAppSceneApple",
                "AppSceneHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NveAppSceneAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
