// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HttpSwiftExample",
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
            name: "HttpSwiftExample",
            dependencies: [
                .product(name: "NativeViewHttpDirect", package: "http"),
            ]
        ),
    ]
)
