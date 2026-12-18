// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HttpSwiftExample",
    platforms: [
        .macOS(.v13),
        .iOS(.v16),
    ],
    dependencies: [
        .package(path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "HttpSwiftExample",
            dependencies: [
                .product(name: "NativeViewHttpDirect", package: "http"),
            ]
        ),
    ]
)
