// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewToggleApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewToggleApple", targets: ["NativeViewToggleApple"]),
        .library(name: "NativeViewToggleSwiftUI", targets: ["NativeViewToggleSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewToggleApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewToggleApple"
        ),
        .target(
            name: "NativeViewToggleSwiftUI",
            dependencies: [
                "NativeViewToggleApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewToggleSwiftUI"
        ),
        .testTarget(
            name: "NativeViewToggleAppleTests",
            dependencies: [
                "NativeViewToggleApple",
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "NativeViewHostTestSupport", package: "swift"),
            ],
            path: "apple/Tests/NativeViewToggleAppleTests"
        ),
        .testTarget(
            name: "NativeViewToggleSwiftUITests",
            dependencies: [
                "NativeViewToggleSwiftUI",
                "NativeViewToggleApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewToggleSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
