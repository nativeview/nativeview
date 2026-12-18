// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewGpuCanvasApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewGpuCanvasApple", targets: ["NativeViewGpuCanvasApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "GpuCanvasHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/GpuCanvasHybridAbi"
        ),
        .target(
            name: "NativeViewGpuCanvasApple",
            dependencies: [
                "GpuCanvasHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewGpuCanvasApple"
        ),
        .testTarget(
            name: "NativeViewGpuCanvasAppleTests",
            dependencies: [
                "NativeViewGpuCanvasApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewGpuCanvasAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
