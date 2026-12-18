// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewGaugeApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewGaugeApple", targets: ["NativeViewGaugeApple"]),
        .library(name: "NativeViewGaugeSwiftUI", targets: ["NativeViewGaugeSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewGaugeApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewGaugeApple"
        ),
        .target(
            name: "NativeViewGaugeSwiftUI",
            dependencies: [
                "NativeViewGaugeApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewGaugeSwiftUI"
        ),
        .testTarget(
            name: "NativeViewGaugeAppleTests",
            dependencies: [
                "NativeViewGaugeApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewGaugeAppleTests"
        ),
        .testTarget(
            name: "NativeViewGaugeSwiftUITests",
            dependencies: [
                "NativeViewGaugeSwiftUI",
                "NativeViewGaugeApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewGaugeSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
