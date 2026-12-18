// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SystemEnvSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "SystemEnvSwiftExample",
            dependencies: [
                .product(name: "NativeViewSystemEnvApple", package: "system-env"),
            ]
        ),
    ]
)
