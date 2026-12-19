// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SyncSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "SyncSwiftExample",
            dependencies: [
                .product(name: "NativeViewSyncDirect", package: "sync"),
            ]
        ),
    ]
)
