// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveVideoApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveVideoAppleCore", targets: ["NveVideoAppleCore"]),
    ],
    targets: [
        .target(
            name: "NveVideoAppleCore",
            path: "apple/Sources/NveVideoAppleCore",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("AVFoundation", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("CoreMedia", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
    ]
)
