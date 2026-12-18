// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HapticsSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "HapticsSwiftExample",
            dependencies: [
                .product(name: "NativeViewHapticsApple", package: "haptics"),
            ]
        ),
    ]
)
