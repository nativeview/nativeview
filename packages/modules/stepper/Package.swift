// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewStepperApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewStepperApple", targets: ["NativeViewStepperApple"]),
        .library(name: "NativeViewStepperSwiftUI", targets: ["NativeViewStepperSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewStepperApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewStepperApple"
        ),
        .target(
            name: "NativeViewStepperSwiftUI",
            dependencies: [
                "NativeViewStepperApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewStepperSwiftUI"
        ),
        .testTarget(
            name: "NativeViewStepperAppleTests",
            dependencies: [
                "NativeViewStepperApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewStepperAppleTests"
        ),
        .testTarget(
            name: "NativeViewStepperSwiftUITests",
            dependencies: [
                "NativeViewStepperSwiftUI",
                "NativeViewStepperApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewStepperSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
