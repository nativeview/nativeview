// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ShareSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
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
