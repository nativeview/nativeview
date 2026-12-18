// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "MediaPickerSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "MediaPickerSwiftExample",
            dependencies: [
                .product(name: "NativeViewMediaPickerApple", package: "media-picker"),
            ]
        ),
    ]
)
