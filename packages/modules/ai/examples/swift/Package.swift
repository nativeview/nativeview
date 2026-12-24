// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "AiSwiftExample",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "AiSwiftExample",
            dependencies: [
                .product(name: "NativeViewAiApple", package: "ai"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
