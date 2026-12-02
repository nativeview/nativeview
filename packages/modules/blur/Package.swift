// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "NveBlurApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NveBlurAppleCore", targets: ["NveBlurAppleCore"]),
    ],
    targets: [
        .target(
            name: "NveBlurAppleCore",
            path: "apple/Sources/NveBlurAppleCore",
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
