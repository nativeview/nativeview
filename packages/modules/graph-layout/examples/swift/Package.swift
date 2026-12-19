// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GraphLayoutSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "GraphLayoutSwiftExample",
            dependencies: [
                .product(name: "NativeViewGraphLayoutDirect", package: "graph-layout"),
            ]
        ),
    ]
)
