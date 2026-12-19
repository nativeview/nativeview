// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewGraphLayout",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewGraphLayoutDirect", targets: ["NativeViewGraphLayoutDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "GraphLayoutHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/GraphLayoutHybridAbi"
        ),
        .target(
            name: "NativeViewGraphLayoutDirect",
            dependencies: [
                "GraphLayoutHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewGraphLayoutDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT"), .define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewGraphLayoutTests",
            dependencies: [
                "NativeViewGraphLayoutDirect",
                "GraphLayoutHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewGraphLayoutTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
