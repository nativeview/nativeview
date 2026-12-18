// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewSliderApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewSliderApple", targets: ["NativeViewSliderApple"]),
        .library(name: "NativeViewSliderSwiftUI", targets: ["NativeViewSliderSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewSliderApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewSliderApple"
        ),
        .target(
            name: "NativeViewSliderSwiftUI",
            dependencies: [
                "NativeViewSliderApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewSliderSwiftUI"
        ),
        .testTarget(
            name: "NativeViewSliderAppleTests",
            dependencies: [
                "NativeViewSliderApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewSliderAppleTests"
        ),
        .testTarget(
            name: "NativeViewSliderSwiftUITests",
            dependencies: [
                "NativeViewSliderSwiftUI",
                "NativeViewSliderApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewSliderSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
