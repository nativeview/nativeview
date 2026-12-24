// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewNativeComponentApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewNativeComponentApple", targets: ["NativeViewNativeComponentApple"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
    ],
    targets: [
        .target(
            name: "NativeViewNativeComponentApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewNativeComponentApple"
        ),
        .testTarget(
            name: "NativeViewNativeComponentAppleTests",
            dependencies: [
                "NativeViewNativeComponentApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewNativeComponentAppleTests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
