// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "IconsSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "IconsSwiftExample",
            dependencies: [
                .product(name: "NativeViewIconsDirect", package: "icons"),
            ]
        ),
    ]
)
