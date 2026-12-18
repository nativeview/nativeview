// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "StorageSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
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
