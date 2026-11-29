// swift-tools-version:6.0
import PackageDescription

// Native Apple leaf for `nve-desktop-menu` (`NVE_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`):
// Swift 6 strict concurrency, direct AppKit `NSMenu` / `NSStatusItem` on macOS and honest
// all-false capability reporting on non-macOS Apple targets (iOS/tvOS/watchOS/visionOS).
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
            name: "NveDesktopMenuApple",
            dependencies: [
                "DesktopMenuHybridAbi",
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
