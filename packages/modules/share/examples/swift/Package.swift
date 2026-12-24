// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ShareSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
        .tvOS(.v16),
        .watchOS(.v9),
        .visionOS(.v1),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "ShareSwiftExample",
            dependencies: [
                .product(name: "NativeViewShareApple", package: "share"),
            ]
        ),
    ]
)
