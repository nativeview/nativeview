// swift-tools-version: 6.0
import Foundation
import PackageDescription

let infoPlistPath = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .appendingPathComponent("Info.plist")
    .path

let package = Package(
    name: "CameraShowcaseApple",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShowcaseKit", targets: ["ShowcaseKit"]),
        .executable(name: "CameraShowcaseApp", targets: ["CameraShowcaseApp"]),
    ],
    dependencies: [
        .package(path: "../../"),
        .package(path: "../../../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "ShowcaseKit",
            dependencies: [
                .product(name: "CameraHybridAbi", package: "camera"),
                .product(name: "NativeViewCameraAppleCore", package: "camera"),
                .product(name: "NativeViewCameraApple", package: "camera"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "Sources/ShowcaseKit"
        ),
        .executableTarget(
            name: "CameraShowcaseApp",
            dependencies: [
                "ShowcaseKit",
                .product(name: "NativeViewCameraApple", package: "camera"),
            ],
            path: "Sources/CameraShowcaseApp",
            linkerSettings: [
                .unsafeFlags([
                    "-Xlinker", "-sectcreate",
                    "-Xlinker", "__TEXT",
                    "-Xlinker", "__info_plist",
                    "-Xlinker", infoPlistPath,
                ]),
            ]
        ),
        .testTarget(
            name: "ShowcaseKitTests",
            dependencies: [
                "ShowcaseKit",
                .product(name: "CameraHybridAbi", package: "camera"),
                .product(name: "NativeViewCameraAppleCore", package: "camera"),
                .product(name: "NativeViewCameraApple", package: "camera"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "Tests/ShowcaseKitTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
