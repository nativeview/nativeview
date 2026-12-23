// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StorageSwiftExample",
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
            name: "StorageSwiftExample",
            dependencies: [
                .product(name: "NativeViewStorageDirect", package: "storage"),
                .product(name: "NativeViewStorageApple", package: "storage"),
            ]
        ),
    ]
)
