// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AssetsSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "AssetsSwiftExample",
            dependencies: [
                .product(name: "NativeViewAssetsDirect", package: "assets"),
            ]
        ),
    ]
)
