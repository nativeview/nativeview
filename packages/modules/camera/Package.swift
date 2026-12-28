// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewCameraApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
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
            cSettings: [.unsafeFlags(["-I", "\(Context.packageDirectory)/../media-fit/cxx/include"])],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AVFoundation", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("CoreMedia"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("ImageIO"),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("VideoToolbox", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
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
