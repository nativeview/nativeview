// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NativeViewContextMenuApple",
    platforms: [.macOS(.v13), .iOS(.v16), .tvOS(.v16), .watchOS(.v9), .visionOS(.v1)],
    products: [
        .library(name: "NativeViewContextMenuApple", targets: ["NativeViewContextMenuApple"]),
        .library(name: "NativeViewContextMenuSwiftUI", targets: ["NativeViewContextMenuSwiftUI"]),
    ],
    dependencies: [
        .package(path: "../../core/host-swift"),
        .package(path: "../../backends/swiftui"),
        .package(path: "../../tools/test-support/swift"),
    ],
    targets: [
        .target(
            name: "NativeViewContextMenuApple",
            dependencies: [
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Sources/NativeViewContextMenuApple"
        ),
        .target(
            name: "NativeViewContextMenuSwiftUI",
            dependencies: [
                "NativeViewContextMenuApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "swiftui/Sources/NativeViewContextMenuSwiftUI"
        ),
        .testTarget(
            name: "NativeViewContextMenuAppleTests",
            dependencies: [
                "NativeViewContextMenuApple",
                .product(name: "NativeViewHost", package: "host-swift"),
            ],
            path: "apple/Tests/NativeViewContextMenuAppleTests"
        ),
        .testTarget(
            name: "NativeViewContextMenuSwiftUITests",
            dependencies: [
                "NativeViewContextMenuSwiftUI",
                "NativeViewContextMenuApple",
                .product(name: "NativeViewSwiftUI", package: "swiftui"),
                .product(name: "NativeViewSwiftUITestSupport", package: "swift"),
                .product(name: "NativeViewHost", package: "host-swift"),
                .product(name: "CNvAbi", package: "host-swift"),
            ],
            path: "swiftui/Tests/NativeViewContextMenuSwiftUITests"
        ),
    ],
    swiftLanguageModes: [.v6]
)
