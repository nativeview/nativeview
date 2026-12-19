// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewParticlesApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewParticlesAppleCore", targets: ["NativeViewParticlesAppleCore"]),
        .library(name: "NativeViewParticlesApple", targets: ["NativeViewParticlesApple"]),
        .library(name: "NativeViewParticlesSwiftUI", targets: ["NativeViewParticlesSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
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
        .target(
            name: "NativeViewParticlesSwiftUI",
            dependencies: [
                "NativeViewParticlesApple",
                "NativeViewParticlesAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewParticlesSwiftUI"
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
