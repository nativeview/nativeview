// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewProgressApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewProgressApple", targets: ["NativeViewProgressApple"]),
        .library(name: "NativeViewProgressSwiftUI", targets: ["NativeViewProgressSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewProgressApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewProgressApple"
        ),
        .target(
            name: "NativeViewProgressSwiftUI",
            dependencies: [
                "NativeViewProgressApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewProgressSwiftUI"
        ),
        .testTarget(
            name: "NativeViewProgressAppleTests",
            dependencies: [
                "NativeViewProgressApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewProgressAppleTests"
        ),
        .testTarget(
            name: "NativeViewProgressSwiftUITests",
            dependencies: [
                "NativeViewProgressSwiftUI",
                "NativeViewProgressApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewProgressSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
