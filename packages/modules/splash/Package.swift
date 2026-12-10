// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSplashApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSplashApple", targets: ["NativeViewSplashApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "SplashHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/SplashHybridAbi"
        ),
        .target(
            name: "NativeViewSplashAppleCore",
            path: "apple/Sources/NativeViewSplashAppleCore",
            linkerSettings: [
                .linkedFramework("Foundation"),
            ]
        ),
        .target(
            name: "NativeViewSplashApple",
            dependencies: [
                "SplashHybridAbi",
                "NativeViewSplashAppleCore",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSplashApple"
        ),
    ],
    swiftLanguageModes: [.v6]
)
