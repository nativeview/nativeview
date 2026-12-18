// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSegmentedControlApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSegmentedControlApple", targets: ["NativeViewSegmentedControlApple"]),
        .library(name: "NativeViewSegmentedControlSwiftUI", targets: ["NativeViewSegmentedControlSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSegmentedControlApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSegmentedControlApple"
        ),
        .target(
            name: "NativeViewSegmentedControlSwiftUI",
            dependencies: [
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewSegmentedControlSwiftUI"
        ),
        .testTarget(
            name: "NativeViewSegmentedControlAppleTests",
            dependencies: [
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSegmentedControlAppleTests"
        ),
        .testTarget(
            name: "NativeViewSegmentedControlSwiftUITests",
            dependencies: [
                "NativeViewSegmentedControlSwiftUI",
                "NativeViewSegmentedControlApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewSegmentedControlSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
