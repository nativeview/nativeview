// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "VideoSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "VideoSwiftExample",
            dependencies: [
                .product(name: "NativeViewVideoApple", package: "video"),
            ]
        ),
    ]
)
