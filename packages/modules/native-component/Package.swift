// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewNativeComponentApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewNativeComponentApple", targets: ["NativeViewNativeComponentApple"]),
        .library(name: "NativeViewNativeComponentSwiftUI", targets: ["NativeViewNativeComponentSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewNativeComponentApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewNativeComponentApple"
        ),
        .target(
            name: "NativeViewNativeComponentSwiftUI",
            dependencies: [
                "NativeViewNativeComponentApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewNativeComponentSwiftUI"
        ),
        .testTarget(
            name: "NativeViewNativeComponentAppleTests",
            dependencies: [
                "NativeViewNativeComponentApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewNativeComponentAppleTests"
        ),
        .testTarget(
            name: "NativeViewNativeComponentSwiftUITests",
            dependencies: [
                "NativeViewNativeComponentSwiftUI",
                "NativeViewNativeComponentApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewNativeComponentSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
