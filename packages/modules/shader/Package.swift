// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewShaderApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewShaderApple", targets: ["NativeViewShaderApple"]),
        .library(name: "NativeViewShaderSwiftUI", targets: ["NativeViewShaderSwiftUI"]),
        .library(name: "NativeViewShaderWatchOS", targets: ["NativeViewShaderWatchOS"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/watchos"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewShaderApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewShaderApple",
            linkerSettings: [
                .linkedFramework("Foundation"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Metal", .when(platforms: [.macOS, .iOS, .tvOS, .visionOS])),
            ]
        ),
        .target(
            name: "NativeViewShaderSwiftUI",
            dependencies: [
                "NativeViewShaderApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewShaderSwiftUI"
        ),
        .target(
            name: "NativeViewShaderWatchOS",
            dependencies: [
                "NativeViewShaderApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Sources/NativeViewShaderWatchOS"
        ),
        .testTarget(
            name: "NativeViewShaderAppleTests",
            dependencies: [
                "NativeViewShaderApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewShaderAppleTests"
        ),
        .testTarget(
            name: "NativeViewShaderSwiftUITests",
            dependencies: [
                "NativeViewShaderSwiftUI",
                "NativeViewShaderApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewShaderSwiftUITests"
        ),
        .testTarget(
            name: "NativeViewShaderWatchOSTests",
            dependencies: [
                "NativeViewShaderWatchOS",
                "NativeViewShaderApple",
                .product(name: "NativeViewWatchOS", package: "watchos"),
                .product(name: "NativeViewWatchOSTestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "watchos/Tests/NativeViewShaderWatchOSTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
