// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewAppleCore",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [.library(name: "NativeViewAppleCore", targets: ["NativeViewAppleCore"])],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewAppleCore",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Sources/NativeViewAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreText"),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .testTarget(
            name: "NativeViewAppleCoreTests",
            dependencies: [
                "NativeViewAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "Tests/NativeViewAppleCoreTests"
        ),
    ]
)
