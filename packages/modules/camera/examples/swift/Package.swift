// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CameraSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "CameraSwiftExample",
            dependencies: [
                .product(name: "NativeViewCameraApple", package: "camera"),
            ]
        ),
    ]
)
