// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCameraApple",
    platforms: [.macOS(.v13), .iOS(.v16)],
    products: [
        .library(name: "CameraHybridAbi", targets: ["CameraHybridAbi"]),
        .library(name: "NativeViewCameraAppleCore", targets: ["NativeViewCameraAppleCore"]),
        .library(name: "NativeViewCameraApple", targets: ["NativeViewCameraApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "CameraHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/CameraHybridAbi"
        ),
        .target(
            name: "NativeViewCameraAppleCore",
            dependencies: [
                "CameraHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCameraAppleCore",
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
            name: "NativeViewCameraApple",
            dependencies: [
                "CameraHybridAbi",
                "NativeViewCameraAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewCameraApple"
        ),
        .testTarget(
            name: "NativeViewCameraAppleTests",
            dependencies: [
                "CameraHybridAbi",
                "NativeViewCameraAppleCore",
                "NativeViewCameraApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/tests/NativeViewCameraAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
