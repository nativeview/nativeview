// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "LinkingSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "LinkingSwiftExample",
            dependencies: [
                .product(name: "NativeViewLinkingApple", package: "linking"),
            ]
        ),
    ]
)
