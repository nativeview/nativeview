// swift-tools-version:6.0
import PackageDescription

// Native Apple leaf for `nve-desktop-menu` (`NVE_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`):
// Swift 6 strict concurrency wrapping the single canonical ARC Objective-C `NveDesktopMenuAppleCore`
// (`NSMenu` / `NSStatusItem` on macOS; honest all-false capability reporting on non-macOS Apple OSes).
let package = Package(
    name: "NveDesktopMenuApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "DesktopMenuHybridAbi", targets: ["DesktopMenuHybridAbi"]),
        .library(name: "NveDesktopMenuApple", targets: ["NveDesktopMenuApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "DesktopMenuHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/DesktopMenuHybridAbi",
            publicHeadersPath: "include"
        ),
        .target(
            name: "NveDesktopMenuAppleCore",
            path: "apple/Sources/NveDesktopMenuAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
            ]
        ),
        .target(
            name: "NveDesktopMenuApple",
            dependencies: [
                "DesktopMenuHybridAbi",
                "NveDesktopMenuAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveDesktopMenuApple"
        ),
        .testTarget(
            name: "NveDesktopMenuAppleTests",
            dependencies: [
                "NveDesktopMenuApple",
                "DesktopMenuHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NveDesktopMenuAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
