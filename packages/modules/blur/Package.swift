// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NativeViewBlurApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewBlurAppleCore", targets: ["NativeViewBlurAppleCore"]),
    ],
    targets: [
        .target(
            name: "NativeViewBlurAppleCore",
            path: "apple/Sources/NativeViewBlurAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
    ]
)
