// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewMediaPickerApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewMediaPickerApple", targets: ["NativeViewMediaPickerApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "MediaPickerHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/MediaPickerHybridAbi"
        ),
        .target(
            name: "NativeViewMediaPickerAppleCore",
            path: "apple/Sources/NativeViewMediaPickerAppleCore",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("ImageIO"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("PhotosUI", .when(platforms: [.iOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
            ]
        ),
        .target(
            name: "NativeViewMediaPickerApple",
            dependencies: [
                "MediaPickerHybridAbi",
                "NativeViewMediaPickerAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewMediaPickerApple",
            swiftSettings: [.define("NV_MODULE_AUTOREGISTER")]
        ),
        .testTarget(
            name: "NativeViewMediaPickerAppleTests",
            dependencies: [
                "NativeViewMediaPickerApple",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewMediaPickerAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
