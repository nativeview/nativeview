// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewWebSocket",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NativeViewWebSocket", targets: ["NativeViewWebSocket"])],
    dependencies: [.package(path: "../../core/host-swift")],
    targets: [
        .target(
            name: "NativeViewWebSocket",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewWebSocket",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(name: "ConnectionTests", dependencies: ["NativeViewWebSocket"], path: "apple/Tests"),
    ]
)
