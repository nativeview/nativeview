// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewParticlesApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewParticlesAppleCore", targets: ["NativeViewParticlesAppleCore"]),
        .library(name: "NativeViewParticlesApple", targets: ["NativeViewParticlesApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewParticlesAppleCore",
            path: "apple/Sources/NativeViewParticlesAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewParticlesApple",
            dependencies: [
                "NativeViewParticlesAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewParticlesApple"
        ),
        .testTarget(
            name: "NativeViewParticlesAppleTests",
            dependencies: [
                "NativeViewParticlesApple",
                "NativeViewParticlesAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewParticlesAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
