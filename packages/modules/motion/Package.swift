// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMotion",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMotionDirect", targets: ["NativeViewMotionDirect"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "MotionHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/MotionHybridAbi"
        ),
        .target(
            name: "NativeViewMotionDirect",
            dependencies: [
                "MotionHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewMotionDirect",
            swiftSettings: [.define("NV_NO_DIRECT_C_CLIENT")]
        ),
        .testTarget(
            name: "NativeViewMotionTests",
            dependencies: [
                "NativeViewMotionDirect",
                "MotionHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewMotionTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
