// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewTextInputApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewTextInputApple", targets: ["NativeViewTextInputApple"]),
        .library(name: "NativeViewTextInputSwiftUI", targets: ["NativeViewTextInputSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewTextInputApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewTextInputApple"
        ),
        .target(
            name: "NativeViewTextInputSwiftUI",
            dependencies: [
                "NativeViewTextInputApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewTextInputSwiftUI"
        ),
        .testTarget(
            name: "NativeViewTextInputAppleTests",
            dependencies: [
                "NativeViewTextInputApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewTextInputAppleTests"
        ),
        .testTarget(
            name: "NativeViewTextInputSwiftUITests",
            dependencies: [
                "NativeViewTextInputSwiftUI",
                "NativeViewTextInputApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
            ],
            path: "swiftui/Tests/NativeViewTextInputSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
