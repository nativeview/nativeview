// swift-tools-version: 6.0
import PackageDescription

// Two library products: `NativeViewNotificationsApple` for the app (Direct-FFI host + runtime ABI)
// and `NativeViewNotificationsExtensionApple` for the Notification Service Extension `.appex`, which
// depends on Foundation + UserNotifications only so the extension stays far below iOS's memory
// limit for service extensions.
let package = Package(
    name: "NativeViewNotificationsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewNotificationsApple", targets: ["NativeViewNotificationsApple"]),
        .library(name: "NativeViewNotificationsExtensionApple", targets: ["NativeViewNotificationsExtensionApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NotificationsHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NotificationsHybridAbi"
        ),
        .target(
            name: "NativeViewNotificationsAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewNotificationsAppleCore",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("UserNotifications"),
            ]
        ),
        .target(
            name: "NativeViewNotificationsApple",
            dependencies: [
                "NotificationsHybridAbi",
                "NativeViewNotificationsAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewNotificationsApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .target(
            name: "NativeViewNotificationsExtensionApple",
            path: "apple/Sources/NativeViewNotificationsExtensionApple",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("UserNotifications"),
            ]
        ),
        .testTarget(
            name: "NativeViewNotificationsAppleTests",
            dependencies: [
                "NativeViewNotificationsApple",
                "NativeViewNotificationsAppleCore",
                "NativeViewNotificationsExtensionApple",
                "NotificationsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewNotificationsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
