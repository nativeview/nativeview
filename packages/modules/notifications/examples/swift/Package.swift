// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NotificationsSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "NotificationsSwiftExample",
            dependencies: [
                .product(name: "NativeViewNotificationsApple", package: "notifications"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
