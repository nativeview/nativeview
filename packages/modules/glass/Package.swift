// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewGlassApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewGlassAppleCore", targets: ["NativeViewGlassAppleCore"]),
        .library(name: "NativeViewGlassApple", targets: ["NativeViewGlassApple"]),
        .library(name: "NativeViewGlassSwiftUI", targets: ["NativeViewGlassSwiftUI"]),
        .library(name: "NativeViewGlassWatchOS", targets: ["NativeViewGlassWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
    ],
    targets: [
        .target(
            name: "NativeViewGlassAppleCore",
            path: "apple/Sources/NativeViewGlassAppleCore",
            publicHeadersPath: "include",
            cSettings: [
                .headerSearchPath("../../../cxx/include"),
            ],
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("QuartzCore", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
                .linkedFramework("AppKit", .when(platforms: [.macOS])),
                .linkedFramework("UIKit", .when(platforms: [.iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewGlassApple",
            dependencies: [
                "NativeViewGlassAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewGlassApple"
        ),
        .target(
            name: "NativeViewGlassSwiftUI",
            dependencies: [
                "NativeViewGlassApple",
                "NativeViewGlassAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewGlassSwiftUI"
        ),
        .target(
            name: "NativeViewGlassWatchOS",
            dependencies: [
                "NativeViewGlassApple",
                "NativeViewGlassAppleCore",
                "NativeViewGlassSwiftUI",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewGlassWatchOS"
        ),
        .testTarget(
            name: "NativeViewGlassAppleTests",
            dependencies: [
                "NativeViewGlassApple",
                "NativeViewGlassAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewGlassAppleTests"
        ),
        .testTarget(
            name: "NativeViewGlassSwiftUITests",
            dependencies: [
                "NativeViewGlassSwiftUI",
                "NativeViewGlassApple",
                "NativeViewGlassAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewGlassSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
