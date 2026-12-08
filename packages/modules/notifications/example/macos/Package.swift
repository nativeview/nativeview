// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NotificationsShowcaseApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "NotificationsShowcaseApp", targets: ["NotificationsShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "NativeViewNotificationsApple", package: "notifications"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "NotificationsShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewNotificationsApple", package: "notifications"),
            ],
            path: "Sources/App"
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewNotificationsApple", package: "notifications"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
