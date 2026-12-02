// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NveCameraApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "CameraHybridAbi", targets: ["CameraHybridAbi"]),
        .library(name: "NveCameraAppleCore", targets: ["NveCameraAppleCore"]),
        .library(name: "NveCameraApple", targets: ["NveCameraApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "CameraHybridAbi",
            dependencies: [
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/CameraHybridAbi"
        ),
        .target(
            name: "NveCameraAppleCore",
            dependencies: [
                "CameraHybridAbi",
                .product(name: "CNveAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveCameraAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("CoreMedia"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("ImageIO"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("VideoToolbox"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS])),
            ]
        ),
        .target(
            name: "NveCameraApple",
            dependencies: [
                "CameraHybridAbi",
                "NveCameraAppleCore",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
                .product(name: "NveHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NveCameraApple"
        ),
        .testTarget(
            name: "NveCameraAppleTests",
            dependencies: [
                "CameraHybridAbi",
                "NveCameraAppleCore",
                "NveCameraApple",
                .product(name: "CNveAbi", package: "host-swift"),
                .product(name: "NveHost", package: "host-swift"),
            ],
            path: "apple/tests/NveCameraAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
