// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewBlurApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewBlurAppleCore", targets: ["NativeViewBlurAppleCore"]),
        .library(name: "NativeViewBlurApple", targets: ["NativeViewBlurApple"]),
        .library(name: "NativeViewBlurSwiftUI", targets: ["NativeViewBlurSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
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
        .target(
            name: "NativeViewBlurApple",
            dependencies: [
                "NativeViewBlurAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewBlurApple"
        ),
        .target(
            name: "NativeViewBlurSwiftUI",
            dependencies: [
                "NativeViewBlurApple",
                "NativeViewBlurAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewBlurSwiftUI"
        ),
        .testTarget(
            name: "NativeViewBlurAppleTests",
            dependencies: [
                "NativeViewBlurApple",
                "NativeViewBlurAppleCore",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewBlurAppleTests"
        ),
        .testTarget(
            name: "NativeViewBlurSwiftUITests",
            dependencies: [
                "NativeViewBlurSwiftUI",
                "NativeViewBlurApple",
                "NativeViewBlurAppleCore",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewBlurSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
