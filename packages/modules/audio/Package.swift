// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewAudioApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAudioApple", targets: ["NativeViewAudioApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "AudioHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/AudioHybridAbi"
        ),
        .target(
            name: "NativeViewAudioApple",
            dependencies: [
                "AudioHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAudioApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
