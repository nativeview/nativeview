// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewAppLifecycleApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewAppLifecycleApple", targets: ["NativeViewAppLifecycleApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "AppLifecycleHybridAbi",
            dependencies: [
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "apple/Sources/AppLifecycleHybridAbi"
        ),
        .target(
            name: "NativeViewAppLifecycleApple",
            dependencies: [
                "AppLifecycleHybridAbi",
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostAbi", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewAppLifecycleApple"
        ),
        .testTarget(
            name: "NativeViewAppLifecycleAppleTests",
            dependencies: ["NativeViewAppLifecycleApple"],
            path: "apple/Tests/NativeViewAppLifecycleAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
