// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GpuCanvasSwiftExample",
    platforms: [.macOS(.v13)],
    dependencies: [
        .package(path: "../.."),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .executableTarget(
            name: "GpuCanvasSwiftExample",
            dependencies: [
                .product(name: "NativeViewGpuCanvasApple", package: "gpu-canvas"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
