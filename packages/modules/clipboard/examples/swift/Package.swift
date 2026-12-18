// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ClipboardSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "ClipboardSwiftExample",
            dependencies: [
                .product(name: "NativeViewClipboardApple", package: "clipboard"),
            ]
        ),
    ]
)
