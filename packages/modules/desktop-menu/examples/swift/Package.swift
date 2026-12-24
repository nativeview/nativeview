// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "DesktopMenuSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "DesktopMenuSwiftExample",
            dependencies: [
                .product(name: "NativeViewDesktopMenuApple", package: "desktop-menu"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
