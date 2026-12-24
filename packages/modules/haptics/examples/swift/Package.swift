// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HapticsSwiftExample",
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
            name: "HapticsSwiftExample",
            dependencies: [
                .product(name: "NativeViewHapticsApple", package: "haptics"),
            ]
        ),
    ]
)
