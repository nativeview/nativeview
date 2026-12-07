// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewNotificationsApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewNotificationsApple", targets: ["NativeViewNotificationsApple"]),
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
            path: "apple/Sources/NativeViewNotificationsApple"
        ),
        .testTarget(
            name: "NativeViewNotificationsAppleTests",
            dependencies: [
                "NativeViewNotificationsApple",
                "NotificationsHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewNotificationsAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
